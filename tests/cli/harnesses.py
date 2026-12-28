"""Exercise every adapter together, isolated from real tools, credentials and sessions."""
import json
from pathlib import Path
import subprocess
import sys
import tempfile

CC_SWITCH = set("""
claude-code claude-desktop codex gemini grokbuild opencode openclaw hermes pi mcode
kimi dsh antigravity omp copilot workbuddy codebuddy zcode qoder stepcode
""".split())


def exercise(binary, root):
    env = {"HOME": str(root), "CFFIXED_USER_HOME": str(root), "PATH": "/usr/bin:/bin",
           "PCONTEXT_HOME": str(root / "profile with spaces"), "TMPDIR": str(root) + "/"}

    def call(*args):
        result = subprocess.run([binary, "--json", *args], cwd=root, env=env,
                                text=True, capture_output=True, timeout=30)
        assert result.returncode == 0, (args, result.stdout, result.stderr)
        return json.loads(result.stdout) if result.stdout.strip() else {}

    call("init")
    call("methodology", "add", "--id", "qa", "--title", "Release",
         "--body", "ROLLBACK_CHECK", "--scenes", "coding")
    call("memory", "add", "--id", "private", "--title", "Private",
         "--body", "MUST_STAY_PRIVATE", "--scenes", "life-admin")
    call("skill", "add", "review", "--description", "test checklist",
         "--scenes", "coding", "--body", "Inspect test results.")
    # TRAE only supports profiles in which the editor has already created this file.
    for editor in ["Trae", "Trae CN"]:
        prefix = "Library/Application Support" if sys.platform == "darwin" else ".config"
        path = root / prefix / editor / "User/mcp.json"
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text('{"keep":true}')
    entries = call("doctor")["harnesses"]
    ids = [d["id"] for d in entries]
    assert len(ids) == len(set(ids)) and CC_SWITCH.issubset(ids)
    counts = {c: 0 for c in ["instructions", "bundle", "skills", "mcp", "sessions"]}
    paths = set()
    for tool in entries:
        name = tool["id"]
        caps = set(tool["capabilities"])
        assert caps and (name not in CC_SWITCH or "mcp" in caps)
        for c in caps:
            counts[c] += 1
        args = ("attach", name, "--scenes", "coding")
        plan = call(*args, "--dry-run")
        assert plan["actions"], name
        for change in plan["actions"]:
            dest = Path(change.get("path") or change["link_path"])
            assert dest.is_relative_to(root) and dest not in paths, (name, dest)
            paths.add(dest)
            assert not dest.exists() or dest.read_text() == '{"keep":true}', (name, dest)
        report = call(*args)
        assert bool(report["mcp_config_path"]) == ("mcp" in caps)
        assert bool(report["skills_linked"]) == ("skills" in caps)
        if "instructions" in caps or "bundle" in caps:
            raw = Path(report["instructions_path"]).read_text()
            assert "ROLLBACK_CHECK" in raw and "MUST_STAY_PRIVATE" not in raw, name
            assert ("pcontext_search" in raw) == ("mcp" in caps), name
        assert not call(*args)["backups_created"], name
    call("reapply")
    doctor = call("doctor")
    assert not doctor["issues"], doctor["issues"]
    for tool in entries:
        name = tool["id"]
        if "mcp" in tool["capabilities"]:
            check = call("mcp", "test", "--binding", name)
            assert check["ok"] and check["stdio"] and "pcontext_search" in check["tools"], name
            assert check["scope"]["mounted_scenes"] == ["core", "coding"], name
            assert "pcontext_vault_request" not in check["tools"], name
        removed = call("detach", name)
        assert removed["mcp_removed"] == ("mcp" in tool["capabilities"]), name
        assert removed["instructions_cleaned"] == bool({"instructions", "bundle"} & set(tool["capabilities"])), name
        assert bool(removed["skills_removed"]) == ("skills" in tool["capabilities"]), name
    assert call("doctor")["bindings_count"] == 0
    for target in paths:
        assert not target.is_symlink(), target
        if target.exists():
            assert "pcontext" not in target.read_text().lower(), target
    print(f"OK {len(ids)} adapters, {len(CC_SWITCH)} CC Switch apps, {counts}")


if __name__ == "__main__":
    exe = Path(sys.argv[1] if len(sys.argv) > 1 else "target/debug/pcontext").resolve(strict=True)
    with tempfile.TemporaryDirectory(prefix="harness checks ") as home:
        exercise(exe, Path(home).resolve())
