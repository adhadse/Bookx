"""The ports scenario runner: the order file, the watch mode transform of a dev script, the scenario files."""
import importlib.util
import os
import tomllib
import unittest
from argparse import Namespace
from pathlib import Path

HERE = Path(__file__).resolve().parent
PORTS = HERE.parent / "ports-scenarios"
spec = importlib.util.spec_from_file_location("ports_run", PORTS / "run.py")
run = importlib.util.module_from_spec(spec)
spec.loader.exec_module(run)


def watch(pause=1.5, slow=1.0):
    w = run.Watch.__new__(run.Watch)
    w.pause, w.slow, w.proc, w.n = pause, slow, None, 0
    return w


class Order(unittest.TestCase):
    def test_every_scenario_is_in_the_order_file_and_the_other_way_round(self):
        names = {f.stem for f in (PORTS / "scenarios").glob("*.toml")}
        order = [l.strip() for l in (PORTS / "order.txt").read_text().splitlines() if l.strip() and not l.startswith("#")]
        self.assertEqual(names - set(order), set(), "scenarios missing from order.txt")
        self.assertEqual(set(order) - names, set(), "order.txt names a scenario that does not exist")
        self.assertEqual(len(order), len(set(order)), "a scenario twice in order.txt")

    def test_ordered_puts_the_listed_first_and_the_rest_last(self):
        files = sorted((PORTS / "scenarios").glob("*.toml"))
        out = run.ordered(files)
        self.assertEqual(out[0].stem, "start_quit")
        self.assertEqual({f.stem for f in out}, {f.stem for f in files})

    def test_every_scenario_file_parses_and_has_steps_or_is_manual(self):
        for f in (PORTS / "scenarios").glob("*.toml"):
            s = tomllib.loads(f.read_text(encoding="utf-8"))
            self.assertTrue(s.get("title"), f.name)
            self.assertTrue(s.get("step") or s.get("mode") == "manual-only", f.name)


class WatchScript(unittest.TestCase):
    def test_a_pause_follows_every_command_and_the_waits_are_stretched(self):
        script, added = watch(pause=1.5, slow=2.0).script("library:wide,wait:1000,reader:next,quit")
        self.assertEqual(
            script,
            "library:wide,wait:1500,wait:2000,reader:next,wait:1500,wait:3000,quit",
        )
        # 1.5 after each of the two commands, 3 before quit, one second more for the stretched wait
        self.assertAlmostEqual(added, 1.5 + 1.5 + 3.0 + 1.0)

    def test_it_keeps_the_commands_in_order_and_adds_nothing_to_them(self):
        original = "library:import={fix}/plain,wait:2500,read:1,wait:3500,quit"
        script, _ = watch().script(original)
        kept = [c for c in script.split(",") if not c.startswith("wait:")]
        self.assertEqual(kept, [c for c in original.split(",") if not c.startswith("wait:")])

    def test_a_bad_wait_is_left_alone(self):
        script, _ = watch().script("wait:abc,quit")
        self.assertTrue(script.startswith("wait:abc"))


class Env(unittest.TestCase):
    def test_scenarios_do_not_forward_to_a_running_instance_by_default(self):
        a = Namespace(exe="x", cli="y", work="w", out="o")
        ctx = run.Ctx(a, "n")
        self.assertEqual(ctx.env({})["BOOKX_NO_FORWARD"], "1")
        self.assertEqual(ctx.env({"BOOKX_NO_FORWARD": "0"})["BOOKX_NO_FORWARD"], "0")


if __name__ == "__main__":
    unittest.main()
