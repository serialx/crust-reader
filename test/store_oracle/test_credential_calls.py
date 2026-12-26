"""Compare KO login and header scratch through success and every allocation refusal."""
from io import BytesIO
import lzma
from pathlib import Path
import unittest

from corpus import case, hidden
from leaf_records import check, pack, run
from ordered import Difference, EVENT
from test_leaves import WIDTHS, plain

PIN = Path(__file__).with_name('credential_calls.xz')
DOMAINS = {1: 'str', 2: 'str', 3: 'str', 4: 'cpp', 6: 'rust', 7: 'rust', 8: 'rust'}


def scenarios():
    for n in WIDTHS:
        value = dict(cfgVersion=3, serverType=1, syncBehavior=1, password=plain(17).decode(),
                     password_obf=hidden(plain(n)), headers=[dict(value_obf=hidden(plain(n)))])
        yield f'width-{n}', case('ko', value)
    for fault in ('decode', 'query'):
        yield fault, case('ko', value, 'load@' + fault)
    # Both keys exist. An invalid first choice triggers the legacy rewrite.
    value['password_obf'] = '!'
    yield 'invalid', case('ko', value)
    yield 'save', case('ko', value, 'load@encode')
    value['password_obf'] = hidden(plain(49)) + '\0!'
    yield 'boundary', case('ko', value)


def capture():
    cases = list(scenarios())
    lines = dict(cases)
    faults = []
    for name, step, op, data, result in run(cases, '--leaves'):
        yield name, step, data, result
        if '@' in op:
            continue
        prefix = ' '.join(lines[name].split()[:5 + step])
        for kind, ordinal, *_ in EVENT.iter_unpack(data):
            if kind in DOMAINS:
                faults.append((len(faults), f'{prefix}@{DOMAINS[kind]}{ordinal}'))
    # End each scenario at the refused command, including terminal C++ refusals.
    for index, step, op, data, result in run(faults, '--leaves'):
        yield index, step, data, result


class CredentialCalls(unittest.TestCase):
    def test_fallback_and_refusals(self):
        outcomes = {}
        with lzma.open(PIN) as stream:
            for name, step, data, result in capture():
                try:
                    check(stream, data, result)
                except Difference as error:
                    raise Difference(f'{name} step {step + 1}: {error}') from None
                if step == 0 and name in ('width-97', 'decode'):
                    outcomes[name] = data, result
            if stream.read(1):
                raise Difference('extra credential record')
        # Force legacy precedence with the original event order.
        events, valid = outcomes['width-97']
        with self.assertRaisesRegex(Difference, '^result$'):
            check(BytesIO(pack(events, valid)), events, outcomes['decode'][1])


if __name__ == '__main__':
    unittest.main()
