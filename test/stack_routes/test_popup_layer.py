"""Guard the audit of the Rust popup layer: its table and its routes."""

import unittest

from linked import ConfigError
import popup_layer as popups


class PopupLayer(unittest.TestCase):
    def test_a_layer_table_may_not_change(self):
        def slots(**changed):
            table = {f"{popups.OWNER}.{key}": name for key, name in popups.SLOTS.items()}
            return {"all": {**table, "Menu.PresentationSource.replay": "xp_menu_replay", **changed}}

        table = slots()
        self.assertEqual(popups.split_slots(table), popups.SLOTS)
        self.assertEqual(table["all"], {"Menu.PresentationSource.replay": "xp_menu_replay"})
        with self.assertRaisesRegex(ConfigError, "Review the popup layer bindings"):
            popups.split_slots(slots(**{popups.OWNER + ".DetachedRows.more": "xp_popup_layer_more"}))

    def test_the_ends_of_a_chain(self):
        self.assertEqual(popups.asker(("a", popups.ABOVE)), ("a",))
        self.assertEqual(popups.asker(("a", popups.SHOW, popups.CAPTURE)), ("a", popups.SHOW, popups.CAPTURE))
        self.assertEqual(popups.captured_by(("a", popups.SHOW, popups.CAPTURE)), popups.SHOW)
        self.assertIsNone(popups.captured_by((popups.CAPTURE,)))
        self.assertTrue(popups.transient(("a", popups.SHOW, popups.CAPTURE)))
        # A sleep picture of a layer asks for rows that can be prepared again.
        self.assertFalse(popups.transient(("xp_native_sleep_capture", popups.ROWS, popups.CAPTURE)))

    def test_each_popup_before_sleep_has_a_route(self):
        rows = [dict(task="loop", prefix=(name, popups.SUBMIT), total=100 + i) for i, name in enumerate(popups.LANES.values())]
        self.assertEqual(sorted(popups.lanes(rows).values()), [100, 101, 102])
        self.assertEqual(popups.lanes([*rows, dict(rows[0], total=500), dict(rows[1], prefix=(rows[1]["prefix"][0],), total=900)]),
                         popups.lanes(rows) | {"loop/" + next(iter(popups.LANES)): 500})
        with self.assertRaisesRegex(ConfigError, "Missing popup before sleep"):
            popups.lanes(rows[1:])


if __name__ == "__main__":
    unittest.main()
