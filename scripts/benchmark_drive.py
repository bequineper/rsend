#!/usr/bin/env python3
"""Controlled, one-shot synthetic Drive benchmark. No cleanup or personal files."""
import hashlib
import json
import os
from pathlib import Path
import signal
import subprocess
import sys
import time
import uuid

SIZE = 500_000_000
CAP = 4_700_000_000  # Conservative aggregate link-byte threshold below 5 GB.
VARIANTS = ("pure", "optimized", "native", "adaptive")
REMOTE = "RSend Testes:"
BINARY = Path(__file__).resolve().parents[1] / "src-tauri/target/release/rsend-benchmark"

def counters():
    raw = subprocess.check_output(["netstat", "-ibn"], text=True, timeout=2)
    rows = {}
    for line in raw.splitlines()[1:]:
        fields = line.split()
        if len(fields) >= 10 and fields[2].startswith("<Link#"):
            rows[(fields[0], fields[2])] = (int(fields[6]), int(fields[9]))
    if not rows or not any(name.startswith("en") for name, _ in rows):
        raise RuntimeError("link counters unavailable")
    return rows

class Budget:
    def __init__(self):
        self.initial = counters()
    def used(self):
        current = counters()
        if any(k not in current or current[k][0] < v[0] or current[k][1] < v[1] for k, v in self.initial.items()):
            raise RuntimeError("link counters reset or disappeared")
        return sum(now[0] + now[1] - sum(self.initial.get(k, (0, 0))) for k, now in current.items())

def checked_run(args, budget):
    if budget.used() >= CAP:
        raise RuntimeError("traffic threshold reached")
    started = time.monotonic()
    env = {k: v for k, v in os.environ.items() if not k.startswith("RCLONE_") or k in ("RCLONE_CONFIG", "RCLONE_CONFIG_PASS")}
    proc = subprocess.Popen(args, stdout=subprocess.PIPE, stderr=subprocess.PIPE, start_new_session=True, env=env)
    try:
        while True:
            try:
                out, _ = proc.communicate(timeout=0.5)
                break
            except subprocess.TimeoutExpired:
                if budget.used() >= CAP:
                    raise RuntimeError("traffic threshold reached")
                if time.monotonic() - started > 1800:
                    raise RuntimeError("command timeout")
        if budget.used() >= CAP:
            raise RuntimeError("traffic threshold reached")
        if proc.returncode:
            raise RuntimeError("benchmark command failed")
        return out, time.monotonic() - started
    except BaseException:
        try:
            os.killpg(proc.pid, signal.SIGTERM)
        except ProcessLookupError:
            pass
        try:
            proc.communicate(timeout=2)
        except subprocess.TimeoutExpired:
            try:
                os.killpg(proc.pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
            proc.communicate()
        raise

def sha256(path):
    digest = hashlib.sha256()
    with path.open("rb") as stream:
        for chunk in iter(lambda: stream.read(4 * 1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()

def main():
    if len(sys.argv) == 1:
        print("DRY RUN: 500 MB synthetic; 4 uploads, 4 reverse-order downloads and 1 direct rclone download; no deletion.")
        print("Remote: RSend Testes; link-byte stop threshold: 4.7 GB; SHA-256 per download.")
        return
    if sys.argv[1:] != ["--run"] or sys.platform != "darwin" or not BINARY.is_file():
        raise RuntimeError("requires macOS, --run and the release benchmark binary")
    rclone = next((str(p) for p in map(Path, ("/opt/homebrew/bin/rclone", "/usr/local/bin/rclone", "/usr/bin/rclone")) if p.is_file()), None)
    if not rclone:
        raise RuntimeError("rclone unavailable")
    base = Path.home() / "Documents/Skydive/rsend-benchmark"
    base.mkdir(parents=True, exist_ok=True)
    if base.is_symlink():
        raise RuntimeError("symlink base")
    sandbox = "rsend-bench-" + uuid.uuid4().hex
    # Fail closed across invocations: this initial traffic budget may be spent only once.
    with (base / "stage1-started").open("x", encoding="utf-8") as marker:
        marker.write(sandbox + "\n")
        marker.flush()
        os.fsync(marker.fileno())
    run = base / sandbox
    run.mkdir(mode=0o700)
    source_dir = run / "input"
    source_dir.mkdir()
    out_dir = run / "out"
    out_dir.mkdir()
    for variant in VARIANTS:
        (out_dir / variant).mkdir()
    with (run / "journal.jsonl").open("x", encoding="utf-8") as journal:
        def record(item):
            journal.write(json.dumps(item, sort_keys=True) + "\n")
            journal.flush()
            os.fsync(journal.fileno())
            print(json.dumps(item, sort_keys=True), flush=True)
        record({"event": "created", "sandbox": sandbox, "size": SIZE, "cap": CAP})
        budget = None
        try:
            version = subprocess.check_output([rclone, "version"], text=True, timeout=10).splitlines()[0]
            record({"event": "environment", "rcloneVersion": version, "architecture": os.uname().machine, "osRelease": os.uname().release, "benchmarkBinarySha256": sha256(BINARY)})
            source = source_dir / "synthetic.bin"
            digest = hashlib.sha256()
            with source.open("xb") as stream:
                remaining = SIZE
                while remaining:
                    chunk = os.urandom(min(4 * 1024 * 1024, remaining))
                    stream.write(chunk)
                    digest.update(chunk)
                    remaining -= len(chunk)
                stream.flush()
                os.fsync(stream.fileno())
            expected_hash = digest.hexdigest()
            record({"event": "source", "sha256": expected_hash})
            budget = Budget()
            names, _ = checked_run([rclone, "listremotes"], budget)
            if REMOTE not in names.decode().splitlines():
                raise RuntimeError("requested remote unavailable")
            existing, _ = checked_run([rclone, "lsf", REMOTE, "--dirs-only"], budget)
            if sandbox + "/" in existing.decode().splitlines():
                raise RuntimeError("sandbox already exists")
            checked_run([rclone, "mkdir", REMOTE + sandbox], budget)
            listing, _ = checked_run([rclone, "lsf", REMOTE + sandbox], budget)
            if listing.strip():
                raise RuntimeError("sandbox not empty")
            for variant in VARIANTS:
                remote_dir = REMOTE + sandbox + "/" + variant
                checked_run([rclone, "mkdir", remote_dir], budget)
                listing, _ = checked_run([rclone, "lsf", remote_dir], budget)
                if listing.strip():
                    raise RuntimeError("variant directory not empty")
            for direction, order in (("upload", VARIANTS), ("download", tuple(reversed(VARIANTS)))):
                for variant in order:
                    root = source_dir if direction == "upload" else out_dir / variant
                    before = budget.used()
                    raw, wall = checked_run([str(BINARY), str(root), sandbox, variant, direction], budget)
                    after = budget.used()
                    result = json.loads(raw)
                    wanted = ("rclone-pure" if variant == "pure" else "rclone-optimized" if variant == "optimized" else "native-rust-" + direction)
                    verified = None
                    if direction == "download":
                        downloaded = root / "synthetic.bin"
                        verified = downloaded.is_file() and downloaded.stat().st_size == SIZE and sha256(downloaded) == expected_hash
                    record({"event": "transfer", "variant": variant, "direction": direction,
                            "wallSeconds": wall, "mbps": SIZE * 8 / wall / 1_000_000,
                            "linkBytes": after - before, "result": result, "sha256Verified": verified})
                    if result.get("engine") != wanted or verified is False:
                        raise RuntimeError("engine fallback or integrity mismatch")
            # Direct terminal baseline reads the pure upload into a fresh local directory.
            direct = out_dir / "direct"
            direct.mkdir()
            target = direct / "synthetic.bin"
            if target.exists():
                raise RuntimeError("direct target already exists")
            before = budget.used()
            _, wall = checked_run([rclone, "copyto", REMOTE + sandbox + "/pure/synthetic.bin", str(target)], budget)
            verified = target.is_file() and target.stat().st_size == SIZE and sha256(target) == expected_hash
            record({"event": "transfer", "variant": "direct-terminal", "direction": "download", "wallSeconds": wall, "mbps": SIZE * 8 / wall / 1_000_000, "linkBytes": budget.used() - before, "sha256Verified": verified})
            if not verified:
                raise RuntimeError("direct terminal integrity mismatch")
            record({"event": "complete", "linkBytes": budget.used()})
        except Exception as exc:
            observed = None
            if budget is not None:
                try:
                    observed = budget.used()
                except Exception:
                    pass
            record({"event": "aborted", "reason": str(exc) if isinstance(exc, RuntimeError) else type(exc).__name__, "linkBytes": observed})
            raise

if __name__ == "__main__":
    try:
        main()
    except Exception:
        print("Benchmark aborted; inspect the local journal.", file=sys.stderr)
        sys.exit(1)
