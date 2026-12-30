"""Cold SD menu guards are selected separately from the lane recording."""
import json
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

import core_set
import sd_list_replay as replay
import select_cases as plan


STEP = json.loads(core_set.CORE.read_text())['step']


class ColdListTests(unittest.TestCase):
    def test_guards_follow_reader_list_and_sleep_paths(self):
        for source in ('epub/children/displayed.rs', 'scene/list/record.rs', 'sleep_device/bands.rs'):
            path = 'rust/crates/xp-ffi/src/app/' + source
            for machines in (['x3'], ['x4'], ['x3', 'x4']):
                with self.subTest(path=path, machines=machines):
                    parts = plan.select({path}, [{path: ['files']}], STEP, machines=machines)[2]
                    names = {n for n in parts['guard'] if n.startswith('sd-list/')}
                    expected = {f'sd-list/{m}-{mode}' for m in machines for mode in ('cold', 'sleep-menu')}
                    self.assertEqual(names, expected)
                    for n in names:
                        command = 'sd_list_replay.py --machine ' + n.split('/')[1][:2]
                        self.assertEqual(plan.runner(n), command + (' --sleep-menu' if n.endswith('menu') else ''))
                    with tempfile.TemporaryDirectory() as temp:
                        path_list = Path(temp) / 'plan'
                        path_list.write_text('\n'.join(names))
                        self.assertEqual(core_set.planned(path_list, {}), names)
        parts = plan.select({'docs/crust-differences.md'}, [{}], STEP)[2]
        self.assertFalse(any(n.startswith('sd-list/') for n in parts['guard']))

    def test_hold_and_sleep_are_distinct_scripts(self):
        for machine in ('x3', 'x4'):
            for group in ('bookmarks', 'clippings', 'menu'):
                steps = replay.steps_for(core_set.suite(), machine, group)
                self.assertIn('shot:restored', steps)
                self.assertEqual('shot:sleep' in steps, group == 'menu')
                self.assertEqual('shot:again-popup' in steps, group != 'menu')

    def test_first_popup_cannot_be_missing(self):
        events = [dict(step='shot', name=name, t=0, file='list.png', pixels_sha256='list')
                  for name in ('list', 'restored', 'again', 'popup', 'again-popup')]
        events.extend(dict(step='mark', name=name, panel_refreshes=i)
                      for i, name in enumerate(('entry', 'shown', 'hold', 'back')))
        with (patch.object(replay.capture, 'records', side_effect=[[], events]),
              patch.object(replay.capture, 'check_ui_font'),
              patch.object(replay.capture, 'activity_at', return_value='EpubReaderBookmarks'),
              patch.object(replay.capture, 'check_picture'),
              self.assertRaisesRegex(ValueError, 'First popup absent')):
            replay.verify(Path('case'), None, 'bookmarks', 3)
