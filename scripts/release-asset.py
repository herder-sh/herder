#!/usr/bin/env python3
"""Downloads a release's file and checks where it was built, before anything uses it.

    scripts/release-asset.py asset TAG NAME DIR  the file NAME of the release TAG
    scripts/release-asset.py run RUN DIR         the package repos of a workflow run on a tag
    scripts/release-asset.py --self-test         checks the checker, without the network

Prints the path of the checked file, or nothing when the release or run does not hold it, which
the caller decides about. Fails when a file is there but its provenance does not verify.

A file verifies with a GitHub artifact attestation made in this repository, on the tag it is
published under, by the workflow that builds it, on a GitHub-hosted runner. Files released
before herder's releases carried attestations verify by the digests in PINNED instead.

Needs `gh`, signed in.
"""

import contextlib
import hashlib
import io
import json
import os
import re
import subprocess
import sys
import tempfile
from pathlib import Path

REPO = os.environ.get("GITHUB_REPOSITORY", "herder-sh/herder")

# Only these files, under this tag, with exactly this content. Delete v0.32.0's once a release
# after it is out with its package repos, and v0.34.7's once a later release's appcast verifies.
PINNED = {
    # Built by release.yml at v0.34.7 on the owner's self-hosted Mac, while hosted macOS runners
    # were unavailable: its attestation verifies but for --deny-self-hosted-runners.
    ("v0.34.7", "appcast.xml"):
        "b237e391eb3550470502ee6e0b10af26187763f12ac9042932e2416f753f64ff",
    ("v0.32.0", "appcast.xml"):
        "c6a07d2bddce57defda90c32f28016df98dd208ed6774e691ae1280e655c242a",
    ("v0.32.0", "herder-web-0.32.0.tar.gz"):
        "8c9c9a7933b24dd2859a4ff38c888e280cc3392787066029512557678b0fef06",
    ("v0.32.0", "herder-pkgs-0.32.0.tar"):
        "4b1f53e6859bcd30e1b9dbb64c93498d3cbe7fc725fd782881e0d9fb93934273",
    ("v0.32.0", "herder-0.32.0-x86_64-unknown-linux-musl.tar.gz"):
        "c5211db4683de6c78b860e82f6b53cc247ba31762ef5e1901a839da5f2e48c5b",
    ("v0.32.0", "herder-0.32.0-aarch64-unknown-linux-musl.tar.gz"):
        "4982055f46054fdb9e2580335c042da0b5db1eb10410b674d048dc5c45627a45",
}


def gh(*args: str) -> str:
    """What `gh` prints. A failure of any kind, an API error included, stops the script."""
    done = subprocess.run(["gh", *args], stdout=subprocess.PIPE, text=True)
    if done.returncode:
        sys.exit(f"gh {' '.join(args)} failed")
    return done.stdout


def verify(path: Path, tag: str) -> None:
    pinned = PINNED.get((tag, path.name))
    if pinned:
        with path.open("rb") as file:
            digest = hashlib.file_digest(file, "sha256").hexdigest()
        if digest != pinned:
            sys.exit(f"{path.name} of {tag} is {digest}, not {pinned}")
        return
    # The signer is the workflow whose job attests, so packages.yml also when release.yml calls it.
    signer = "packages.yml" if path.name.startswith("herder-pkgs-") else "release.yml"
    ref = f"refs/tags/{tag}"
    gh("attestation", "verify", str(path), "--repo", REPO,
       "--cert-identity", f"https://github.com/{REPO}/.github/workflows/{signer}@{ref}",
       "--source-ref", ref, "--deny-self-hosted-runners")


def asset(tag: str, name: str, folder: str) -> Path | None:
    release = json.loads(gh("api", f"repos/{REPO}/releases/tags/{tag}"))
    if name not in [a["name"] for a in release["assets"]]:
        return None
    gh("release", "download", tag, "--repo", REPO, "--pattern", name, "--dir", folder)
    path = Path(folder) / name
    verify(path, tag)
    return path


def run(run_id: str, folder: str) -> Path | None:
    """The herder-pkgs artifact, which a run has once the packages' install checks passed."""
    if not run_id.isdecimal():
        sys.exit(f"{run_id} is not a run's number")
    api = f"repos/{REPO}/actions/runs/{run_id}"
    info = json.loads(gh("api", api))
    source = (info["path"].split("@")[0], info["event"])
    if source not in [(".github/workflows/release.yml", "push"),
                      (".github/workflows/packages.yml", "workflow_dispatch")]:
        sys.exit(f"run {run_id} is a {source[1]} run of {source[0]}, not a release's")
    if (info["head_repository"] or {}).get("full_name") != REPO:
        sys.exit(f"run {run_id} is not of this repository's code")
    tag = info["head_branch"] or ""
    # A prerelease never reaches the repos. That this is a tag, not a branch of that name, is
    # what the attestation's source ref says.
    if not re.fullmatch(r"v\d+\.\d+\.\d+", tag):
        sys.exit(f"run {run_id} is on {tag}, not on a release's tag")
    artifacts = json.loads(gh("api", f"{api}/artifacts?name=herder-pkgs"))["artifacts"]
    if all(a["expired"] for a in artifacts):
        return None
    gh("run", "download", run_id, "--repo", REPO, "--name", "herder-pkgs", "--dir", folder)
    path = Path(folder) / f"herder-pkgs-{tag[1:]}.tar"
    if not path.is_file():
        sys.exit(f"run {run_id} has no {path.name}")
    verify(path, tag)
    return path


def self_test() -> list[str]:
    global gh
    real, errors = gh, []
    good = {"path": ".github/workflows/release.yml", "event": "push", "head_branch": "v9.0.0",
            "head_repository": {"full_name": REPO}}
    kept = [{"expired": False}]
    PINNED[("v8.0.0", "appcast.xml")] = hashlib.sha256(b"as released").hexdigest()

    def check(what, call, want, *, names=(), info=good, artifacts=kept, content=b"x",
              attested=None, api_down=False):
        """`attested` is the (signer, tag) the stand-in for GitHub has an attestation from."""
        def fake(*args):
            if args[0] == "api":
                if api_down:
                    sys.exit("gh failed")
                if "/releases/" in args[1]:
                    return json.dumps({"assets": [{"name": n} for n in names]})
                return json.dumps({"artifacts": artifacts} if "/artifacts" in args[1] else info)
            if args[1] == "download":
                name = args[args.index("--pattern") + 1] if args[0] == "release" else names[0]
                (Path(args[args.index("--dir") + 1]) / name).write_bytes(content)
                return ""
            if attested is None:
                sys.exit("no attestation")
            signer, tag = attested
            wanted = ["attestation", "verify", args[2], "--repo", REPO, "--cert-identity",
                      f"https://github.com/{REPO}/.github/workflows/{signer}@refs/tags/{tag}",
                      "--source-ref", f"refs/tags/{tag}", "--deny-self-hosted-runners"]
            if list(args) != wanted:
                sys.exit("no attestation with that identity")
            return ""

        global gh
        gh = fake
        with tempfile.TemporaryDirectory() as folder, contextlib.redirect_stderr(io.StringIO()):
            try:
                path = call(folder)
                got = path.name if path else "absent"
            except SystemExit:
                got = "refused"
        if got != want:
            errors.append(f"{what}: {got}, not {want}")

    web, pkgs = "herder-web-9.0.0.tar.gz", "herder-pkgs-9.0.0.tar"
    ours, theirs = ("release.yml", "v9.0.0"), ("packages.yml", "v9.0.0")

    def web_of(folder):
        return asset("v9.0.0", web, folder)

    def pkgs_of(folder):
        return asset("v9.0.0", pkgs, folder)

    def appcast_of(folder):
        return asset("v8.0.0", "appcast.xml", folder)

    def of_run(folder):
        return run("1", folder)

    check("an attested file", web_of, web, names=[web], attested=ours)
    check("a file the release lacks", web_of, "absent", names=[pkgs], attested=ours)
    check("an API error", web_of, "refused", names=[web], attested=ours, api_down=True)
    check("a file with no attestation", web_of, "refused", names=[web])
    check("a file of another tag", web_of, "refused", names=[web], attested=("release.yml", "v8.0.0"))
    check("a file of another workflow", web_of, "refused", names=[web], attested=theirs)
    check("the repos", pkgs_of, pkgs, names=[pkgs], attested=theirs)
    check("the repos, not by packages.yml", pkgs_of, "refused", names=[pkgs], attested=ours)
    check("a pinned file", appcast_of, "appcast.xml", names=["appcast.xml"], content=b"as released")
    check("a pinned file, changed", appcast_of, "refused", names=["appcast.xml"],
          attested=("release.yml", "v8.0.0"))
    check("a release run", of_run, pkgs, names=[pkgs], attested=theirs)
    check("a packages run", of_run, pkgs, names=[pkgs], attested=theirs,
          info=good | {"path": ".github/workflows/packages.yml", "event": "workflow_dispatch"})
    check("a run whose artifact expired", of_run, "absent", artifacts=[{"expired": True}])
    check("a run without the artifact", of_run, "absent", artifacts=[])
    check("a run with no attestation", of_run, "refused", names=[pkgs])
    check("a run holding another version", of_run, "refused", names=["herder-pkgs-8.0.0.tar"],
          attested=theirs)
    for what, change in {
        "a pull request's run": {"event": "pull_request"},
        "a run of another workflow": {"path": ".github/workflows/ci.yml"},
        "a run on a branch": {"head_branch": "main"},
        "a run on a prerelease": {"head_branch": "v9.0.0-rc.1"},
        "a fork's run": {"head_repository": {"full_name": "someone/herder"}},
    }.items():
        check(what, of_run, "refused", names=[pkgs], attested=theirs, info=good | change)
    gh = real
    return errors


def main() -> int:
    match sys.argv[1:]:
        case ["--self-test"]:
            errors = self_test()
            for error in errors:
                print(error, file=sys.stderr)
            if not errors:
                print("release-asset.py self-test passed.")
            return 1 if errors else 0
        case ["asset", tag, name, folder]:
            path = asset(tag, name, folder)
        case ["run", run_id, folder]:
            path = run(run_id, folder)
        case _:
            print(__doc__, file=sys.stderr)
            return 2
    if path:
        print(path)
    return 0


if __name__ == "__main__":
    sys.exit(main())
