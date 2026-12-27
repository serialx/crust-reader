"""Ordered parsed-model controls for the release-only linked shapes."""

import unittest

import release_proof as proof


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
        owner = proof.SESSION + "book_loading_log::receive"
        calls = [dict(name="indirect", pc=pc) for pc in ("102", "106")]
        functions = {owner: dict(frame=16, calls=calls)}
        body = "100: lw a0,120(a0)\n102: jalr a0\n104: lw a0,124(a0)\n106: jalr a0\n"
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
            run(body.replace("124(a0)", "120(a0)"))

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
