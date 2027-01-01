"""Ordered parsed-model controls for the release-only linked shapes."""

import unittest

import release_proof as proof
import budgets
import epub_book
import popup_layer
import replay_owners
import splash_text


class ReleaseSplash(unittest.TestCase):
    def measure(self, winner="indic", omit=None):
        target = "xp_splash_replay"
        epub = replay_owners.EPUB
        end = (epub + "book_popup", popup_layer.CAPTURE)
        prefixes = [(epub + "book_initial_section", *end),
                    ("wrapper", "trampoline", "loop", "xp_app_render", epub + "render",
                     budgets.SECTION_START, *end)]
        paths = {"indic": (("xp_shape_visual",), 32),
                 "file": (("xp_native_sd_file_open",), 16),
                 "resident": (("resident",), 0)}
        if omit:
            del paths[omit]
        if winner == "resident":
            paths[winner] = (("resident",), 48)
        chain, extra = paths[winner]
        tail = (target, splash_text.RECORD, *chain)

        def size(path):
            return 16 * len(path)

        rows = [dict(task="render", prefix=p,
                     targets={target: dict(total=size(p + tail) + extra, tail=0)}) for p in prefixes]
        report = dict(routes=rows, tails=[dict(chain=tail)],
                      splash_text=dict(winner=winner, alternatives=list(paths)))
        bounds = splash_text.release_bounds(report, paths, size)
        for row in rows:
            row["prefix"] = list(row["prefix"])
        return budgets.named_conditions(rows, report["tails"], {}), bounds

    def test_both_task_prefixes_keep_the_losing_file_open(self):
        peaks, bounds = self.measure()
        self.assertEqual(len(budgets.check_conditions(peaks)[1]), 2)
        _, failures, evidence = budgets.release_conditions(peaks, bounds)
        self.assertEqual(failures, [])
        for name, total in [("xp_splash_replay", 128), (budgets.STARTUP, 208)]:
            row = evidence["render/" + name]
            self.assertEqual(row["pinned"], "card font file opened")
            self.assertEqual(row["actual"], ["Indic text"])
            self.assertEqual(row["bounds"][row["pinned"]]["total"], total - 16)
            self.assertEqual(row["bounds"]["Indic text"]["total"], total)

    def test_unqualified_winner_fails_even_below_ceiling(self):
        _, failures, _ = budgets.release_conditions(*self.measure("resident"))
        self.assertEqual([actual for _, actual, _ in failures], [["card font in memory"]] * 2)

    def test_missing_losing_condition_fails(self):
        for missing in ("indic", "file"):
            with self.subTest(missing=missing):
                winner = "file" if missing == "indic" else "indic"
                _, failures, _ = budgets.release_conditions(*self.measure(winner, omit=missing))
                self.assertEqual(len(failures), 2)


class ReleaseProof(unittest.TestCase):
    def test_changed_downloading_source_requires_review(self):
        from pathlib import Path
        from unittest.mock import patch
        from linked import ConfigError, digest

        def changed(path):
            return "changed" if path.name == "state.rs" else digest(path)

        with patch("linked.digest", side_effect=changed), self.assertRaisesRegex(ConfigError, "state.rs"):
            proof.downloading_actions(Path(__file__).resolve().parents[2] / "rust/crates")

    def test_downloading_retry_restores_wifi_continuation(self):
        from pathlib import Path
        from opds_browser_rebind import OWNER
        actions = proof.downloading_actions(Path(__file__).resolve().parents[2] / "rust/crates")
        apply, wifi = OWNER + "apply", OWNER + "check_wifi"
        model = {proof.FEEDBACK: [proof.FEEDBACK], wifi: [wifi, "drop owner"]}
        self.assertEqual(proof.apply_paths(actions, OWNER, model.get, len), {apply: [apply, proof.FEEDBACK]})
        self.assertEqual(proof.apply_paths((*actions, "Retry"), OWNER, model.get, len),
                         {apply: [apply, wifi, "drop owner"]})

    def test_inlined_popup_rejects_reordered_calls(self):
        slot = dict(function="popup", address="0x100")
        calls = [dict(name=name, frame=frame) for name, frame in
                 [("malloc", 0), ("memset", 0), ("OptionPopup::OptionPopup()", 16)]]
        functions = {"popup": dict(address="100", frame=16, calls=calls)}
        blocks = {"popup": """100: li a0,704
102: jal 200 <malloc>
104: mv s0,a0
106: beqz a0,110 <popup+0x10>
108: li a2,704
10a: jal 300 <memset>
10c: jal 400 <OptionPopup::OptionPopup()>
110: ret"""}
        self.assertEqual(proof.popup_allocation(slot, functions, blocks)["calls"], calls)
        calls[1], calls[2] = calls[2], calls[1]
        with self.assertRaises(AssertionError):
            proof.popup_allocation(slot, functions, blocks)

    def test_debug_log_must_be_gone(self):
        owner = proof.SESSION + "book_loading_log"
        href = "<xp_ffi::app::epub::book_owner::ReaderBook>::spine_href"
        calls = [dict(name=proof.SESSION + "book"), dict(name="indirect", pc="102"),
                 dict(name="indirect", pc="106"), dict(name=href), dict(name="indirect", pc="112"),
                 dict(name="indirect", pc="116"), dict(name="core::option::unwrap_failed")]
        functions = {owner: dict(frame=32, calls=calls)}
        body = ("100: lw a0,116(a0)\n102: jalr a0\n104: lw a0,120(a0)\n106: jalr a0\n"
                "110: lw a0,116(a0)\n112: jalr a0\n114: lw a0,120(a0)\n116: jalr a0\n")
        events = []

        def edge(caller, target):
            events.append(target)
            return dict(caller_frame=0, callee=dict(frame=16))

        def run(block):
            spec = {"routes": {"load": {"segments": [owner, proof.SESSION + "book_format_log"]}}}
            proof.logs(spec, functions, {owner: block}, edge)
            return spec["routes"]["load"]

        self.assertEqual(run(body), dict(segments=[owner], allowance=["vPortEnterCritical"]))
        self.assertEqual(events, ["vPortEnterCritical", "vPortExitCritical"])
        with self.assertRaises(AssertionError):
            run(body + "108: jal 300 <logPrintf(char const*, ...)>\n")
        with self.assertRaises(AssertionError):
            run(body.replace("114: lw a0,120", "114: lw a0,116"))
        with self.assertRaises(AssertionError):
            run(body.split("110:")[0])
        calls[3]["name"] = "other"
        with self.assertRaises(AssertionError):
            run(body)

    def test_loading_and_toc_use_profile_specific_edges(self):
        book = "xp_ffi::app::epub::book_owner::"
        owner = proof.SESSION + "book_loading_log"
        debug = proof.SESSION + "book_format_log"
        wrapper = proof.SESSION + "book_log_formatted"
        toc = book + "queries::toc"
        cache = f"<{book}BookCache>::toc"
        logger = book + "log::formatted"
        message = book + "log::message"

        def verify(release, functions, edges):
            routes = {"load": {"segments": [owner, book + "queries::spine", owner + "::receive", debug]},
                      "toc": {"segments": ["label", toc, logger]}}
            expected = set(edges)
            epub_book.loans(routes, functions, lambda a, b: expected.remove((a, b)), gh_release=release)
            self.assertFalse(expected)
            return routes["load"]["segments"]

        release = {toc + "_row": {"calls": [dict(name=cache)]}, logger: {}}
        edges = [(owner, f"<{book}ReaderBook>::spine_href"), (toc + "_row", cache), (cache, logger)]
        self.assertEqual(verify(True, release, edges), [owner, debug])
        with self.assertRaises(AssertionError):
            verify(True, {**release, wrapper: {}}, edges)
        with self.assertRaises(AssertionError):
            verify(True, {**release, toc + "_row": {"calls": [dict(name=logger)]}}, edges)
        direct = [(owner, wrapper), (wrapper, debug), (toc + "_row", message), (message, logger)]
        self.assertEqual(verify(False, {message: {}}, direct), [owner, wrapper, debug])

    def test_model_sites_require_each_direct_binding_including_tail_unlock(self):
        def edge(owner, name):
            self.assertEqual(owner, "exit")
            target = {"xp_platform_model_lock": "200", "xp_platform_model_unlock": "300"}[name]
            return dict(callee=dict(frame=0, target=target))

        lock = "100: jalr 24(ra) # 200 <xp_platform_model_lock>\n"
        unlock = "108: jr 16(t1) # 300 <xp_platform_model_unlock>\n"
        proof.model_sites("exit", lock + unlock, edge, 1, 1)
        for block in (lock, unlock, lock + unlock.replace("300", "304"), lock + lock + unlock):
            with self.subTest(block=block), self.assertRaises(AssertionError):
                proof.model_sites("exit", block, edge, 1, 1)

    def test_library_path_requires_the_tail_after_delete(self):
        slots = [dict(field="child_definition_selection_release", function="clear", address="0x100")]
        blocks = {"clear": "100: li a1,0\n102: addi a0,a0,160\n104: j 200 <HtmlPages::resize(unsigned int)>"}
        path = ["clear", "std::unique_ptr<Page, std::default_delete<Page> >::~unique_ptr()", "operator delete(void*)"]
        transcript = [("clear", "HtmlPages::resize(unsigned int)", 0, "tail"),
                      ("HtmlPages::resize(unsigned int)", "std::default_delete<Page>::operator()(Page*) const [clone .isra.0]", 16, "jal"),
                      ("std::default_delete<Page>::operator()(Page*) const [clone .isra.0]", path[-1], 16, "tail")]

        def run(last):
            events = []

            def edge(a, b):
                old, new, frame, op = transcript[len(events)]
                events.append((a, b))
                self.assertEqual((a, b), (old, new))
                return dict(caller_address="100", caller_frame=frame, callee=dict(op=last if b == path[-1] else op, frame=0))

            chain = path.copy()
            proof.selection_release(chain, 1, slots, blocks, edge)
            self.assertEqual(events, list(zip(chain, chain[1:])))

        run("tail")
        with self.assertRaises(AssertionError):
            run("jal")

    def test_private_symbol_requires_all_calls(self):
        target = "ByteReverseWord32.lto_priv.0.lto_priv.0"
        owner = "wc_AesCbcDecrypt"
        calls = [dict(name=target, frame=0) for _ in range(8)]
        functions = {target: dict(frame=0), owner: dict(frame=64, calls=calls)}
        path = [owner, "ByteReverseWord32"]
        spec = {"routes": {"leaf": dict(segments=path)}}
        proof.clones(spec, functions, None)
        self.assertEqual(path, [owner, target])
        calls.pop()
        with self.assertRaises(AssertionError):
            proof.clones(spec, functions, None)


if __name__ == "__main__":
    unittest.main()
