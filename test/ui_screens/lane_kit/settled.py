"""Bounded state checks for the two live lane fixtures."""
import json


def blocks(run, mark):
    snapshot = json.loads((run / 'heaps' / (mark + '.json')).read_bytes())
    if not snapshot.get('traced') or snapshot.get('missing') != 0:
        raise ValueError(f'{mark}: incomplete allocation trace')
    for region in snapshot['heaps']:
        if region['corrupt']:
            raise ValueError(f'{mark}: corrupt heap')
        for i, site in enumerate(region['sites']):
            _, _, kind, request = region['blocks'][4*i:4*i+4]
            if kind == 2 and site >= 0:
                yield snapshot['siteNames'][site]['fn'].split('+0x')[0], request


def settle_tls(run, do):
    """Keep the immediate observation. Charge every live byte in the settled sample."""
    def sample(name):
        events = (json.loads(line) for line in (run / 'run.jsonl').read_bytes().splitlines())
        row, = (e for e in events if e.get('step') == 'heap' and e['name'] == name)
        # Identify a receive frame for waiting only. Never deduct it from free.
        busy = ('esf_buf_alloc_dynamic', 2312) in set(blocks(run, name))
        return row['guest_ms'], None if busy else (row['free'], row['largest'])

    do('heap:tls-in-flight')
    start, _ = sample('tls-in-flight')
    previous = None
    for i in range(1, 11):
        name = f'tls-probe-{i}'
        do('wait:1', 'heap:' + name)
        now, state = sample(name)
        if now - start >= 10000:
            break
        if state is not None and state == previous:
            do('heap:tls')
            now, final = sample('tls')
            if now - start <= 10000 and final is not None:
                return
            break
        previous = state
    raise ValueError('tls: receive frame or heap did not settle within 10000 guest ms')


def check_login(run, events, calls, ready_at_poll):
    """The first response must stay visible until its picture and heap were captured."""
    routes = [path.partition('?')[0].rsplit('/', 1)[-1] for path in calls]
    if routes[:3] != ['login', 'poll', 'feed'] or not ready_at_poll:
        raise ValueError('sign-in: expected login, completed sign-in capture, poll, feed')
    shots = {e['name']: e for e in events if e.get('step') == 'shot'}
    marks = {e['name']: e for e in events if e.get('step') == 'heap'}
    if shots['sign-in']['pixels_sha256'] == shots['signed-in']['pixels_sha256']:
        raise ValueError('sign-in: challenge and signed-in screens must differ')
    for name, limit in [('sign-in', 15000), ('signed-in', 40000)]:
        elapsed = marks[name]['guest_ms'] - shots['joined']['guest_ms']
        if not 0 < elapsed <= limit:
            raise ValueError(f'{name}: no completed catalog transfer within {limit} guest ms')
        for site, size in blocks(run, name):
            if ('layered::Storage>::new' in site or site == 'xp_ui_plan_create'
                    or (site == 'freeink::X3BandTransfer::prepare()' and size != 16)):
                raise ValueError(f'{name}: draw still in progress at {site}')
