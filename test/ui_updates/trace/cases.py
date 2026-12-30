"""Synthetic public inputs for the synchronous update owner."""
import json

NAMES = """current check-error newer install wrong-device install-error popup buffered
no-list paint-error bad-build sd invalid probe-error too-small too-large device-error
write-error wrong-image cache cache-error empty zero one group32 duplicate
download update delete delete-error get-error dir-error crc-error magic-error read-error
heap-error fetch-error open-error invalid-json bad-version bad-fill resize limit reload
nested stale cursor visit-refused progress-replay only-missing only-update all-installed bank-edge""".split()


def manifest(case):
    if case == 'reload':
        return manifest('zero') + b'\0' + manifest('group32')
    if case == 'invalid-json':
        return b'{'
    groups = []
    if case in ('one', 'duplicate', 'group32', 'bad-fill'):
        groups.append(dict(tag='latin', label='Latin'))
    if case == 'duplicate':
        groups.append(dict(tag='latin', label='Duplicate'))
    if case == 'group32':
        groups += [dict(tag=f't{i}', label=f'Script {i}') for i in range(1, 32)]

    def part(name, size):
        return dict(name=name + '.cpfont', size=size, crc32=123)

    def family(name, *files):
        return dict(name=name, scripts=['latin', 't31'], description='Public' if name != 'Newer' else '',
                    files=files)

    families = [family('Installed', part('ok', 1023)),
                family('Partial', part('ok', 512), part('missing', 1024)),
                family('Newer', part('old', 1048576)),
                family('Absent', part('one', 1024), part('two', 512))]
    if case in ('only-missing', 'only-update', 'all-installed'):
        families = [families[{'only-missing': 3, 'only-update': 2, 'all-installed': 0}[case]]]
    if case in ('paced', 'wrapped', 'back', 'home', 'failed'):
        families = [family('Absent', part('one', 1024), part('two', 512)) if case == 'paced'
                    else family('Absent', part('one', 1024))]
    if case in ('ttf-folder', 'ttf-loose', 'ttf-update-all'):
        vector = family('Installed', part('missing', 1024))
        families = [vector, families[2]] if case == 'ttf-update-all' else [vector]
    if case == 'bad-fill':
        del families[-1]['files'][-1]['crc32']
    return json.dumps(dict(version=2 if case == 'bad-version' else 1, baseUrl='https://example.org/',
                           scriptGroups=groups, families=[] if case == 'empty' else families)).encode()
