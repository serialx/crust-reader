"""Extract the three startup calls and two resource reads for the host driver."""
import re


def install(base):
    main = (base / 'src/main.cpp').read_text()
    boot = main.split('ko::load();', 1)[1].split('UITheme::getInstance().reload();', 1)[0]
    calls = [s.strip() for s in boot.strip().split(';') if s.strip()]
    if len(calls) != 3:
        raise ValueError('unexpected startup sequence')
    resources = (base / 'src/activities/RustAppResources.cpp').read_text()
    snapshot = resources.split('.settings_snapshot = ', 1)[1].split('.recent_missing', 1)[0]
    available = re.findall(r'static_cast<uint8_t>\((.*?)\),', snapshot)[1]
    count = resources.split('.opds_count = []() -> uint32_t { return ', 1)[1].split(';', 1)[0]
    (base / 'Joint.inc').write_text(
        f'void home() {{ ordered::emit(ordered::Home, {available}, {count}); }}\n'
        'void boot(int refused) {\n' +
        ''.join(f'  step({i}, refused, [] {{ return {call}; }});\n' for i, call in enumerate(calls)) +
        '}\n')

    # Keep the original order. Only the locale installation is a board stub.
    recent = main.split('timezones::applyToClock();', 1)[1].split('xp_servers_load();', 1)[0]
    actions = {
        'xp_recent_load()': 'ordered::emit(ordered::Done, 0, xp_recent_load());',
        'I18N.setLanguage(static_cast<Language>(SETTINGS.language))': 'ordered::emit(ordered::Done, 1, SETTINGS.language);',
        # LiveSync runs ko::read under the native lock and reports success.
        'ko::load()': 'ordered::emit(ordered::Done, 2, KOREADER_STORE.loadFromFile());',
    }
    (base / 'RecentBoot.inc').write_text('\n'.join(actions[s.strip()] for s in recent.split(';') if s.strip()))
