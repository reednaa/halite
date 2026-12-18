"""Compare single-worker CPU throughput on the same machine."""
import json
import statistics
import subprocess
import sys


def benchmark(binary):
    result = subprocess.check_output([
        binary, "--benchmark", "--backend", "cpu", "--threads", "1",
        "--seconds", "3", "--json",
    ])
    return json.loads(result)["salts_per_second"]


reference, candidate = sys.argv[1:]
samples = [[], []]
for iteration in range(3):
    for index in (0, 1) if iteration % 2 == 0 else (1, 0):
        samples[index].append(benchmark((reference, candidate)[index]))
before, after = map(statistics.median, samples)
print(f"Reference {before:,.0f}, candidate {after:,.0f} salts/s ({after/before:.1%})")
if after < before * 0.85:
    sys.exit("CPU throughput fell by more than 15%")
