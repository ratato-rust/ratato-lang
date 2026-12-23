from pathlib import Path
import os, platform, statistics, subprocess, time, json
exe = Path(os.environ.get("CARGO_TARGET_DIR", "target")).resolve()/"release"/("rat.exe" if os.name=="nt" else "rat")
samples=[]
for i in range(35):
    start=time.perf_counter_ns()
    run=subprocess.run([exe, "run", "tests/hello.rat"],capture_output=True,timeout=10,check=True)
    ms=(time.perf_counter_ns()-start)/1e6
    if run.stdout!=b"Hello, Ratato!\n" or run.stderr:
        raise RuntimeError("Unexpected result")
    if i>=5:
        samples.append(ms)
print(json.dumps(dict(system=platform.platform(),cpu=platform.machine(),
    rust=subprocess.check_output(["rustc","-V"],text=True).strip(),profile="release",
    mode="process + source read + run + output",warmup=5,n=len(samples),
    median_ms=statistics.median(samples), min_ms=min(samples),max_ms=max(samples),
    samples_ms=samples),indent=2))
