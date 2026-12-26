"""The lookup identities stay fixed even if other EPUB fields retire."""
import unittest

from dictionary_rebind import rebind_lookup
from linked import ConfigError, declared_leaf

# Production field order from 932e8e317 data/leaf-offsets.h, including the QR null.
J5D = """
render_margins render_geometry render_restore_bw render_discard_bw render_orientation loan_count
protection_index file_seek file_size path_remove_tree storage_read_release paint_pixel status_facts
fonts_ensure_loaded settings_snapshot settings_render_spec settings_orientation settings_font_size
settings_line_spacing settings_alignment settings_focus_reading settings_inversion
settings_ble_enabled input_sources input_facts input_pressed input_screen_point input_screen_tap
input_raw_contact render_busy file_open_read file_open_write file_read file_write file_close
path_remove path_rename path_mkdir native_path_hash heap_snapshot radio_peer time_services
time_start_sync wifi_connected wifi_disconnect restart_reader text_storage selection_layout
sync_disable_sleep popup_open popup_close popup_active popup_show popup_dismiss popup_input end_open
end_close end_load end_menu_active end_input end_view state_open_path state_set_open_path
state_reset_reader_count store_document has_sync_credentials subscribers document_io event_codec
event_append log log_enabled input_snapshot cache_lock cache_unlock scratch_claim scratch_release
inflate_oom_log build_allocator hyphen_language file_position file_flush framebuffer_lend
framebuffer_restore render_physical_query render_physical_operation image_read_window display_source
framebuffer_view child_list_theme child_qr_encode child_lookup_init child_lookup_drop
child_lookup_open child_lookup_index child_lookup_find child_lookup_discard
child_definition_payload_lookup child_definition_payload_plain child_definition_payload_native
child_definition_payload_drop child_definition_heap child_definition_payload_clear_text
child_definition_payload_release child_definition_payload_find child_definition_payload_commit
child_definition_selection_view child_definition_selection_release child_definition_layout
child_definition_headword child_definition_page_bytes child_dictionary_popup_layout child_wait_paint
clipping_physical local_calendar storage_read_file storage_write_file_atomic key_platform
""".split()
REQUESTS = {
    "child_lookup_open": "open",
    "child_lookup_index": "index",
    "child_lookup_find": "find",
    "child_definition_payload_find": "payloadFind",
}


def table(fields):
    return [dict(field=field, index=i, function=f"readerLookup::{REQUESTS.get(field, 'other')}()")
            for i, field in enumerate(fields)]


def verify(rows):
    routes = {name: dict(segments=["owner", f"readerLookup::{name}(old)"]) for name in REQUESTS.values()}
    att = dict(edges=[])
    rebind_lookup(dict(routes=routes), rows, {}, att)
    return [(edge["callee"], edge["mechanism"].split()[2]) for edge in att["edges"]
            if edge["kind"] == "linked EPUB dictionary request"]


class LookupSlots(unittest.TestCase):
    def check_layout(self, fields, indices, offsets, log_offset):
        rows = table(fields)
        self.assertEqual(4 * declared_leaf(rows, "log")["index"], log_offset)
        self.assertEqual(verify(rows), [(f"readerLookup::{name}()", str(n))
                                       for name, n in zip(REQUESTS.values(), indices, strict=True)])
        self.assertEqual([4 * declared_leaf(rows, field)["index"] for field in ("file_read", "file_close")],
                         offsets)

    def test_declared_positions(self):
        self.check_layout(J5D, [93, 94, 95, 104], [128, 136], 280)
        packed = [f for f in J5D if not f.startswith("end_")]
        self.check_layout(packed, [87, 88, 89, 98], [128, 136], 256)
        self.check_layout(packed[1:], [86, 87, 88, 97], [124, 132], 252)
        # READERS (f087d21b9) retires nine settings words and document_io.
        readers = [f for f in J5D if not f.startswith("settings_") and f != "document_io"]
        self.check_layout(readers, [83, 84, 85, 94], [92, 100], 240)
        self.check_layout([f for f in readers if not f.startswith("end_")],
                          [77, 78, 79, 88], [92, 100], 216)

    def test_wrong_target_or_stale_slot(self):
        for name in REQUESTS:
            with self.subTest(name=name):
                rows = table(J5D)
                row = declared_leaf(rows, name)
                row["function"] = "readerLookup::other()"
                with self.assertRaises(AssertionError):
                    verify(rows)
                with self.assertRaises(ConfigError):
                    declared_leaf(table(J5D)[1:], name)
