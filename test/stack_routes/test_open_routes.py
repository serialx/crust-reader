"""Pin the routes that wait for a stack decision. Nothing else may pass a limit."""

import copy
import unittest

import budgets
import open_routes
import replay

PAGE = "xp_epub_page_replay"
LISTS = "xp_reader_list_replay"
READER = "xp_epub_reader_replay"


def row(prefix, task="render", **targets):
    values = {name: dict(total=total, tail=0) for name, total in targets.items()}
    return dict(task=task, prefix=prefix, targets=values, total=max(targets.values()), pc="0", dispatch_depth=0)


def failures(routes):
    return budgets.replay_budgets(routes, replay.LIMITS)[1]


class PinnedList(unittest.TestCase):
    def test_contents(self):
        """Seven render routes replay the open EPUB page. Both of its exports count the same route."""
        pinned = open_routes.load()
        totals = []
        for entry in pinned.values():
            self.assertRegex(entry["end"], ".")
            self.assertEqual(entry["task"], "render")
            self.assertEqual(entry["targets"].keys(), {PAGE, READER})
            total, = set(entry["targets"].values())
            self.assertGreater(total, replay.LIMITS["render"] - budgets.RESERVE)
            totals.append(total)
        self.assertEqual(sorted(totals), [5952, 5952, 6000, 6080, 6080, 6160, 6160])

    def test_the_list_is_not_a_ceiling(self):
        for limits in (budgets.LOOP, budgets.RENDER):
            self.assertTrue({PAGE, READER}.isdisjoint(name.split("/")[0] for name in limits))


class OpenRoutes(unittest.TestCase):
    def setUp(self):
        self.routes = [row(["render", "a"], xp_epub_page_replay=8336, xp_reader_list_replay=7168),
                       row(["render", "b"], xp_reader_list_replay=6096),
                       row(["render", "c"], xp_reader_list_replay=5856),
                       row(["loop", "a"], "loop", xp_epub_page_replay=8240)]
        self.pinned = open_routes.measure(self.routes, replay.LIMITS)

    def verdict(self, routes, extra=()):
        return open_routes.verdict(failures(routes) + list(extra), routes, replay.LIMITS, self.pinned)

    def test_listed_routes_alone_exit_1(self):
        self.assertEqual(len(self.pinned), 3)
        code, lines = self.verdict(self.routes)
        self.assertEqual(code, 1)
        self.assertEqual(lines, ["OPEN: only the 3 listed routes (4 exports) are above a limit"])
        self.assertTrue(open_routes.listed(self.routes[0], replay.LIMITS, self.pinned))

    def test_any_growth_exits_2(self):
        # The second route stays below the peak of its group, and still counts.
        for index, target in ((0, PAGE), (0, LISTS), (1, LISTS), (3, PAGE)):
            routes = copy.deepcopy(self.routes)
            cell = routes[index]["targets"][target]
            cell["total"] += 1
            routes[index]["total"] = max(v["total"] for v in routes[index]["targets"].values())
            code, lines = self.verdict(routes)
            self.assertEqual(code, 2, (index, target))
            self.assertIn(f"{cell['total'] - 1} -> {cell['total']} B", lines[0])
            self.assertFalse(open_routes.listed(routes[index], replay.LIMITS, self.pinned))

    def test_an_unlisted_route_exits_2(self):
        for extra in (row(["render", "d"], xp_reader_list_replay=5872),
                      row(["render", "b"], xp_epub_page_replay=5872),
                      row(["render", "c"], "loop", xp_reader_list_replay=7408)):
            code, lines = self.verdict(self.routes + [extra])
            self.assertEqual(code, 2)
            self.assertIn("not listed", lines[0])

    def test_other_failures_are_never_covered(self):
        for failure in (("d1-transfer-child-exit", 1, 9000, 8192), ("replay/render/" + PAGE, 8352, 5856),
                        ("xtc-chapters/render", 5872, 5856)):
            code, lines = self.verdict(self.routes, [failure])
            self.assertEqual(code, 2, failure)
            self.assertIn("UNEXPECTED", lines[-1])

    def test_a_broken_named_ceiling_is_not_an_open_route(self):
        prefix = list(budgets.paths.HOME[0][1])
        peak = budgets.paths.HOME[0][2]
        name = "xp_home_replay/" + budgets.paths.HOME[0][0]
        routes = self.routes + [row(prefix, xp_home_replay=peak + 16)]
        code, lines = self.verdict(routes)
        self.assertEqual(code, 2)
        self.assertIn(name, lines[0])

    def test_an_improvement_asks_for_a_new_list(self):
        routes = copy.deepcopy(self.routes[:3])
        routes[1]["targets"][LISTS]["total"] = routes[1]["total"] = 6080
        code, lines = self.verdict(routes)
        self.assertEqual(code, 1)
        self.assertEqual(sum("improved" in line for line in lines), 2)

    def test_no_open_route_exits_0(self):
        self.assertEqual(open_routes.verdict([], [self.routes[2]], replay.LIMITS, {}), (0, []))


if __name__ == "__main__":
    unittest.main()
