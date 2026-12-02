"""Summarize composition_profile CSV using nearest-rank percentiles.
Only measured samples are aggregated; cold/warmup rows stay in the raw CSV.
Usage: python tools/summarize-composition-profile.py input.csv output.json
"""
import csv
import json
import math
import sys
from collections import defaultdict
from pathlib import Path


def summarize(source):
    groups = defaultdict(list)
    with Path(source).open(encoding="utf-8", newline="") as stream:
        for row in csv.DictReader(stream):
            if row["phase"] == "measure":
                key = tuple(row[name] for name in ("width", "height", "scenario", "pool", "cache"))
                groups[key].append(row)
    result = []
    for key, rows in groups.items():
        entry = dict(zip(("width", "height", "scenario", "pool", "cache"), key))
        entry["samples"] = len(rows)
        for field, label in (("cpu_encode_ns", "cpu"), ("gpu_ns", "gpu")):
            values = sorted(float(row[field]) for row in rows if row[field])
            entry[label + "_samples"] = len(values)
            for percentile in (50, 95, 99):
                entry[f"{label}_p{percentile}_us"] = (
                    values[math.ceil(len(values) * percentile / 100) - 1] / 1000
                    if values else None
                )
        entry["allocations"] = sum(int(row["blur_allocations"]) for row in rows)
        entry["retained_bytes"] = max(int(row["retained_texture_bytes"]) for row in rows)
        entry["profile_dropped"] = max(int(row["profile_dropped"]) for row in rows)
        result.append(entry)
    return result


if __name__ == "__main__":
    if len(sys.argv) != 3:
        sys.exit("usage: summarize-composition-profile.py input.csv output.json")
    summary = summarize(sys.argv[1])
    if not summary:
        sys.exit(f"no 'measure' rows in {sys.argv[1]}; nothing to summarize")
    Path(sys.argv[2]).write_text(json.dumps(summary, indent=2), encoding="utf-8")
