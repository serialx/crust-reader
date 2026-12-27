"""The paint frame remains live under actions, icons, measurement and text, but not status."""

from collections import defaultdict
from types import SimpleNamespace
import unittest
from unittest.mock import patch

import current
import list_frame
import screen_stack


class HeaderCharge(unittest.TestCase):
    def test_resident_header(self):
        head, measure = list_frame.HEADER
        paint = head + "::{closure#2}"
        text, width = "xp_ffi::app::text_paint::paint", "xp_native_width"
        fit = "xp_ui::header::passive::home_title::<measure>"
        status, action, image = "xp_native_list_status", list_frame.HEADER_ACTIONS, "xp_ui_plan_image"
        calls = defaultdict(set, {head: {paint, status}, paint: {action, image, measure, text, fit}, fit: {width}, text: {width}})
        frames = {fn: 16 for fn in (head, status, action, image, measure, text, fit, width)}
        frames[paint] = 144
        im = SimpleNamespace(frame=frames, outgoing=calls.__getitem__)
        routes = {"mode-painted-text-0": dict(task="render", chain=["xp_app_render", text, width]),
                  "icon": dict(task="render", chain=[image])}
        totals = {}

        def linked(*path):
            for a, b in zip(path, path[1:]):
                self.assertIn(b, calls[a])
            return list(path)

        def record(label, task, path):
            linked(*path)
            totals[label.split("/")[-1]] = sum(frames[n] for n in path)

        def continuation(label, task, prefix, root):
            record(label, task, [*prefix, root])

        with patch.object(list_frame, "headers", return_value={"Home": [head, paint, measure]}):
            screen_stack.resident_headers(im, routes, lambda row: row["chain"], linked, continuation, record, "release")
        self.assertEqual(totals, {"header": 176, "xp_native_header_actions": 176, status: 32, "text-0": 192,
                                  "title-SD-0": 192, "icon-0": 176})

    def test_inherited_header(self):
        head, measure = list_frame.HEADER
        paint = head + "::{closure#2}"
        targets = (measure, list_frame.HEADER_ACTIONS, current.TEXT_PAINT + "paint")
        functions = {head: {"calls": [{"name": paint}]}, paint: {"calls": [{"name": measure}]}}
        routes = {leaf: {"segments": ["render", head, leaf]} for leaf in targets}
        current.charge_header_paint(routes, functions)
        for leaf in targets:
            self.assertEqual(routes[leaf]["segments"], ["render", head, paint, leaf])
