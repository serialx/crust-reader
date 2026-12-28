"""Reproduce the stock X3 family index with the full selector inventory."""
from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / 'ui_screens'))
import core_set
import select_cases

CHILDREN = set("""
About KeyboardLayouts LanguageSelect ClockSettings TimezonePicker WifiSelection
SleepTimeoutInterval TextSettings ButtonRemap ClearCache StatusBarSettings
KOReaderSettings KeyboardEntry OpdsServerList OpdsSettings BleSettings
HomeButtonSettings NetworkModeSelection CrossPointWebServer OtaUpdate
FontDownload PluginCatalog PluginHubInstall KOReaderAuth OpdsBookBrowser
""".split())


def groups():
    inventory = select_cases.inventory()
    for group in core_set.suite()['groups']:
        names = sorted(n for n in inventory.get(group['id'], []) if n.startswith('x3-'))
        activities = {s['activity'] for s in group['screens'] if 'x3' in s.get('machines', ['x3'])}
        if not names:
            continue
        if activities & {'SettingsList', 'Settings'}:
            family = 'Settings'
        elif 'FileBrowser' in activities or 'SdFirmwareUpdate' in activities:
            family = 'Files'
        elif activities & {'Home', 'Boot'}:
            family = 'Home'
        elif activities & CHILDREN and group['id'] not in {'bookmarks', 'library-search'}:
            family = 'Settings'
        else:
            continue
        yield family, group['id'], names


def table():
    yield '# Stock X3 groups by photographed activity, first match wins: Settings/List, Files/SD update, Home/Boot, Settings children in groups.py.'
    for family, group, names in sorted(groups()):
        yield f'{family}\t{group}\t{len(names)}'


if __name__ == '__main__':
    print('\n'.join(table()))
