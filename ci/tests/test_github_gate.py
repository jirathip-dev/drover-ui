import io
import json
import os
import subprocess
import tempfile
import tomllib
import unittest
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from unittest.mock import patch

from ci import github_gate as ci

ROOT = Path(__file__).resolve().parents[2]
WORKFLOWS = ROOT / ".github/workflows"


def sample(name, outcome):
    return {"id": name, "outcome": outcome}


def load(name):
    return tomllib.loads((ROOT / name).read_text(encoding="utf-8"))


def report(*gates, host="ci"):
    return {"jobs": [{"host": {"kind": host}, "gates": gates}]}


FULL = (
    sample("rust/test", {"passed": {"slow": False}}),
    sample("local/ui-checks", {"passed": {"slow": True}}),
    sample("rust/mutants", {"skipped": "nightly"}),
)


class Routing(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        original = Path.cwd()
        os.chdir(self.root)
        self.addCleanup(os.chdir, original)
        ci.git("init", "-q")
        self.commits = []
        for name in ("base", "rust", "docs"):
            Path(name).write_text(name)
            ci.git("add", name)
            ci.git(
                "-c",
                "user.email=test@example.com",
                "-c",
                "user.name=Test",
                "-c",
                "commit.gpgsign=false",
                "commit",
                "-qm",
                name,
            )
            self.commits.append(ci.git("rev-parse", "HEAD"))
        self.base, self.middle, self.head = self.commits
        self.event = {
            "ref": "refs/heads/staging",
            "before": self.base,
            "after": self.head,
        }
        self.body = self.root / "body"

    def push(self, **overrides):
        return ci.selection("push", self.event | overrides, self.head, self.body)[0]

    def test_staging_uses_previous_push_not_last_parent_or_staging_tip(self):
        ci.git("update-ref", "refs/remotes/origin/staging", self.head)
        self.assertEqual(
            self.push(), ["check", "--ci", "--push", "staging", "--base", self.base]
        )
        self.assertEqual(
            ci.git("diff", "--name-only", self.base, self.head).splitlines(),
            ["docs", "rust"],
        )

    def test_main_and_missing_or_invalid_ranges_run_all(self):
        self.assertIn("--all", self.push(ref="refs/heads/main"))
        for first in (None, "", "0" * 40, "b" * 40, self.head, "--help"):
            args = self.push(before=first)
            self.assertIn("--all", args)
            self.assertNotIn("--base", args)
        with self.assertRaises(ValueError):
            self.push(after=self.middle)
        with self.assertRaises(ValueError):
            self.push(ref="refs/heads/other")

    def test_no_change_or_non_ancestor_does_not_report_an_empty_delta(self):
        ci.git(
            "-c",
            "user.email=test@example.com",
            "-c",
            "user.name=Test",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "--allow-empty",
            "-qm",
            "empty",
        )
        other = ci.git("rev-parse", "HEAD")
        args, _, _ = ci.selection(
            "push", dict(self.event, before=self.head, after=other), other, self.body
        )
        self.assertIn("--all", args)
        self.assertIn("--all", self.push(before=other))

    def test_a_path_git_quotes_runs_all(self):
        blob = ci.git("rev-parse", "HEAD:base")
        for path, quoted in (
            ("dist/a b.js", False),
            ("dist/café.js", True),
            ("crates/drover-web/src/café.rs", True),
            ('dist/a"b.js', True),
            ("dist/a\\b.js", True),
            ("dist/a\nb.js", True),
            ("dist/\udcff.js", True),
        ):
            with self.subTest(path=ascii(path)):
                ci.git("read-tree", self.head)
                ci.git("update-index", "--add", "--cacheinfo", f"100644,{blob},{path}")
                head = ci.git(
                    "-c",
                    "user.email=test@example.com",
                    "-c",
                    "user.name=Test",
                    "commit-tree",
                    ci.git("write-tree"),
                    "-p",
                    self.head,
                    "-m",
                    "path",
                )
                push = dict(self.event, before=self.head, after=head)
                pr = {"base": {"sha": self.head}, "head": {"sha": head}, "body": None}
                for kind, event in (
                    ("push", push),
                    ("pull_request", {"number": 9, "pull_request": pr}),
                ):
                    args, _, _ = ci.selection(kind, event, head, self.body)
                    self.assertEqual("--all" in args, quoted, kind)
                    self.assertIn(self.head, args)

    def test_nightly_runs_every_regular_gate(self):
        for kind in ("schedule", "workflow_dispatch"):
            args, proof, _ = ci.selection(kind, {}, self.head, self.body)
            self.assertEqual(args, ["check", "--ci", "--all"])
            self.assertEqual(proof, self.head)

    def test_only_a_schedule_on_another_branch_may_test_another_commit(self):
        path = self.root / "event"
        path.write_text("{}")
        summary = self.root / "summary"

        def runner(args, **kwargs):
            ci.REPORT.parent.mkdir(parents=True, exist_ok=True)
            ci.REPORT.write_text(json.dumps(report(*FULL)))
            return subprocess.CompletedProcess(args, 0)

        def run(kind, ref):
            with (
                patch.dict(
                    os.environ,
                    GITHUB_EVENT_NAME=kind,
                    GITHUB_REF=ref,
                    GITHUB_SHA=self.base,
                    RUNNER_TEMP=str(self.root),
                    GITHUB_EVENT_PATH=str(path),
                    GITHUB_STEP_SUMMARY=str(summary),
                ),
                patch.object(ci, "git", return_value=self.head),
                patch.object(ci.subprocess, "run", side_effect=runner),
            ):
                return ci.main()

        self.assertEqual(run("schedule", "refs/heads/main"), 0)
        for kind, ref in (
            ("schedule", "refs/heads/staging"),
            ("workflow_dispatch", "refs/heads/promotion/" + self.base),
        ):
            with self.assertRaises(ValueError):
                run(kind, ref)

    def test_pr_body_is_data_and_uses_event_head(self):
        pr = {
            "head": {"sha": self.head},
            "base": {"sha": self.base},
            "body": "note\n$(false)\n",
        }
        event = {"number": 7, "pull_request": pr}
        args, proof, _ = ci.selection("pull_request", event, self.head, self.body)
        self.assertEqual(
            args,
            [
                "check",
                "--ci",
                "--pr",
                "7",
                "--base",
                self.base,
                "--pr-body",
                str(self.body),
            ],
        )
        self.assertEqual(self.body.read_text(), pr["body"])
        self.assertEqual(proof, self.head)

    def test_pr_merge_must_match_both_event_commits(self):
        commit = ci.git(
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.com",
            "commit-tree",
            "HEAD^{tree}",
            "-p",
            self.middle,
            "-p",
            self.head,
            "-m",
            "merge",
        )
        ci.git("checkout", "--detach", "-q", commit)
        pr = {"base": {"sha": self.middle}, "head": {"sha": self.head}, "body": None}
        event = {"number": 8, "pull_request": pr}
        args, proof, _ = ci.selection("pull_request", event, commit, self.body)
        self.assertEqual(proof, self.head)
        self.assertIn(self.middle, args)
        self.assertEqual(self.body.read_text(), "")
        for key in ("head", "base"):
            wrong = dict(pr, **{key: {"sha": self.base}})
            with self.assertRaises(ValueError):
                ci.selection(
                    "pull_request", dict(event, pull_request=wrong), commit, self.body
                )

    def test_ci_preserves_exit_status_and_rejects_stale_report(self):
        path = self.root / "event"
        path.write_text(json.dumps(self.event))
        summary = self.root / "summary"
        ci.REPORT.parent.mkdir(parents=True)
        ci.REPORT.write_text(json.dumps(report(*FULL)))

        def runner(args, **kwargs):
            self.assertTrue(ci.REPORT.parent.is_dir(), "the warm-cache mark is gone")
            self.assertFalse(ci.REPORT.exists())
            self.assertEqual(kwargs["env"]["GATEKEEPER_HEAD"], self.head)
            self.assertEqual(args, ["./.gatekeeper/run", *self.push_args])
            ci.REPORT.write_text(
                json.dumps(report(sample("rust/test", {"passed": {"slow": False}})))
            )
            return subprocess.CompletedProcess(args, 17)

        self.push_args = self.push()
        with (
            patch.dict(
                os.environ,
                GITHUB_EVENT_NAME="push",
                GITHUB_SHA=self.head,
                RUNNER_TEMP=str(self.root),
                GITHUB_EVENT_PATH=str(path),
                GITHUB_STEP_SUMMARY=str(summary),
            ),
            patch.object(ci, "ancestor", return_value=True),
            patch.object(ci, "git", return_value=self.head),
            patch.object(ci, "named", return_value=True),
            patch.object(ci.subprocess, "run", side_effect=runner),
        ):
            with patch.object(
                ci.subprocess, "run", return_value=subprocess.CompletedProcess([], 0)
            ):
                with self.assertRaises(RuntimeError):
                    ci.main()
                self.assertIn("Incomplete check evidence", summary.read_text())
            self.assertEqual(ci.main(), 17)
            self.assertIn("rust/test", summary.read_text())


class Summary(unittest.TestCase):
    def test_show_each_outcome_without_private_payloads(self):
        pr = sample("core/pr-body", {"passed": {"slow": False}})
        pr["note"] = "no PR body: nothing to check"
        data = report(
            pr,
            sample("core/rules", {"passed": {"slow": True}}),
            sample(
                "core/pin",
                {
                    "cached": {
                        "proof": {"at": 7, "commit": "not for the summary"},
                        "took": 23,
                    }
                },
            ),
            sample("rust/fmt", {"skipped": "out-of-scope"}),
            sample("rust/mutants", {"skipped": "nightly"}),
            sample("rust/doctest", {"off": "not for the summary"}),
            sample("rust/test", {"failed": "not for the summary"}),
            sample("local/test", "over-budget"),
        )
        out = io.StringIO()
        self.assertFalse(ci.summarize(data, ["--push", "staging"], out))
        text = out.getvalue()
        for word in (
            "Passed 1",
            "Cached 1",
            "Skipped 2",
            "Disabled 1",
            "Failed 1",
            "Over budget 1",
            "No PR body 1",
        ):
            self.assertIn(word, text)
        self.assertNotIn("not for the summary", text)
        self.assertEqual(text.count("| \x60"), 8)

    def test_fail_closed_on_incomplete_evidence(self):
        good = sample("core/arch", {"passed": {"slow": False}})
        for data in (
            report(),
            report(good, host="lane"),
            report(good, good),
            report(sample("rust/test", {"other": 1})),
            report(sample("rust/test", {"passed": {}})),
            report(sample("rust/test", {"passed": {"slow": "false"}})),
            report(sample("rust/test", {"cached": {}})),
            report(sample("rust/test", {"skipped": "nightly"})),
            report(sample("bad|id", {"passed": {}})),
        ):
            with self.assertRaises(ValueError):
                ci.summarize(data, [], io.StringIO())
        with self.assertRaises(ValueError):
            ci.summarize(report(good), ["--all"], io.StringIO())

    def test_full_check_needs_every_code_gate(self):
        def full(*gates):
            return ci.summarize(report(*gates), ["--all"], io.StringIO())

        self.assertTrue(full(*FULL))
        for index in (0, 1):
            with self.assertRaises(ValueError):
                full(*FULL[:index], *FULL[index + 1 :])
        for reason in ("out-of-scope", "no-affected-project", "ignored-only"):
            with self.assertRaises(ValueError):
                full(*FULL, sample("rust/clippy", {"skipped": reason}))
        self.assertFalse(full(*FULL, sample("rust/clippy", {"failed": {"exit": 1}})))


COLD_PROPTEST_SECS = 134


class Workflows(unittest.TestCase):
    def test_bug_219_the_property_tests_have_twice_the_time_of_a_cold_swift_build(self):
        budgets = load(".gatekeeper/config.toml")["budgets"]
        self.assertGreaterEqual(budgets.get("rust/proptest", 0), 2 * COLD_PROPTEST_SECS)

    def test_ci_and_nightly_run_the_routing(self):
        for name in ("ci.yml", "nightly.yml"):
            text = (WORKFLOWS / name).read_text(encoding="utf-8")
            self.assertEqual(text.count("run: python3 -B ci/github_gate.py\n"), 1, name)

    def run_linux_tests(self, broken=""):
        with tempfile.TemporaryDirectory() as tmp:
            ran = Path(tmp) / "ran"
            cargo = Path(tmp) / "cargo"
            cargo.write_text('#!/bin/sh\necho "$*" >> "$RAN"\n[ "$*" != "$BROKEN" ]\n', encoding="utf-8")
            cargo.chmod(0o755)
            env = {"PATH": f"{tmp}:{os.environ['PATH']}", "RAN": str(ran), "BROKEN": broken}
            run = load(".gatekeeper/gates/linux-tests.toml")["run"]
            code = subprocess.run(["sh", "-c", run], env=env, check=False).returncode
            return code, ran.read_text(encoding="utf-8").splitlines()

    def test_bug_179_linux_tests_compiles_every_crate_alone_with_and_without_its_dev_dependencies(self):
        paths = load(".gatekeeper/gates/linux-tests.toml")["paths"]
        crates = {path.split("/")[1] for path in paths if path.startswith("crates/")}
        code, ran = self.run_linux_tests()
        check = "check --locked --target x86_64-unknown-linux-gnu"
        roots = {"--lib": "src/lib.rs", "--bins": "src/main.rs", "--tests": "Cargo.toml"}
        built = [(crate, kind) for crate in crates for kind, root in roots.items() if (ROOT / "crates" / crate / root).exists()]
        self.assertTrue({("drover-release", "--lib"), ("drover-release", "--bins")} <= set(built))
        alone = [f"{check} {kind} -p {crate}" for crate, kind in built]
        self.assertEqual((code, sorted(ran)), (0, sorted(alone)))
        with ThreadPoolExecutor() as pool:
            for broken, (code, _) in zip(alone, pool.map(self.run_linux_tests, alone)):
                self.assertNotEqual(code, 0, broken)

    def test_a_change_to_any_crate_runs_the_ui_checks(self):
        paths = load(".gatekeeper/gates/ui-checks.toml")["paths"]
        trees = [path.removesuffix("**") for path in paths if path.endswith("/**")]
        crates = load("Cargo.toml")["workspace"]["members"]
        self.assertIn("crates/drover-desktop-assets", crates)
        for crate in crates:
            covered = any(f"{crate}/".startswith(tree) for tree in trees)
            self.assertTrue(covered, f"{crate} is outside local/ui-checks")


if __name__ == "__main__":
    unittest.main()
