"""Run receipts.py with the supplemental published-image guards enabled."""
import crosspoint

# receipts.selections and the spawned capture workers both read core_set.suite.
# Extend it only in this command, leaving the stock coverage matrix unchanged.
stock_suite = crosspoint.core_set.suite


def guard_suite():
    suite = stock_suite()
    suite['groups'].extend(crosspoint.supplemental(suite))
    return suite


if __name__ in ('__main__', '__mp_main__'):
    crosspoint.core_set.suite = guard_suite

if __name__ == '__main__':
    try:
        crosspoint.receipts.main()
    except (ValueError, RuntimeError, KeyError, OSError) as error:
        raise SystemExit(str(error)) from error
