# Reproducible benchmark evidence

## 2026-12-31 release smoke test

Tested code: `3483621dcfb133245b9126ed8f0d0b2251fd2c50`.
[Hosted CI run 53022445529](https://github.com/nelson-siebi/faylink/actions/runs/53022445529).
Raw measured values: [release JSON](results/2026-12-31-release.json).
The [initial run](results/2026-12-31-initial.json) used a Python baseline in the
benchmark process instead of a separate client process; do not combine its
absolute results with the revised method.

Linux GitHub runner, synthetic 8 MiB loopback file, two repetitions, identical
SHA-256 verified for all clients; release build. All clients run in separate
processes, fresh output and state directories. GNU time reports process peak RSS
(including runtime/libraries) and CPU; wall time includes startup and disk work.
Durability and publication policies differ between clients.

| Client | Wall time, repeats (ms) | Mean (ms) | Peak RSS, repeats (MiB) |
|---|---:|---:|---:|
| Faylink adaptive (256 KiB checkpoints) | 46.626 / 43.750 | 45.188 | 11.19 / 11.77 |
| Faylink fixed (256 KiB checkpoints) | 43.653 / 44.674 | 44.164 | 13.05 / 13.71 |
| Faylink fixed (64 KiB checkpoints) | 100.078 / 99.253 | 99.666 | 12.21 / 12.28 |
| Python urllib single stream | 56.495 / 50.799 | 53.647 | 23.06 / 23.06 |
| aria2 | 151.774 / 30.781 | 91.278 | 18.17 / 17.99 |

In this run only, 256 KiB fixed checkpoints lowered mean wall time by about
55.7% relative to 64 KiB fixed checkpoints. The adaptive configuration used less
process RSS than fixed-256 KiB in these two trials but was slightly slower on
average. The dataset is too small to establish adaptive ramping effectiveness
under the default measurement window. aria2 variation is substantial, and two
repetitions are not enough to rank clients. No WAN comparison or IDM result.

## Reproduce

```sh
cargo build --release --locked -p faylink-runtime --bin faylink
python benchmarks/run.py --faylink target/release/faylink --repeats 5
```

On Windows use `faylink.exe`. Install aria2 separately if desired. An external
authorized foreground client can be supplied using `--external-label` and
`--external-command` (arguments with literal URL/destination placeholders);
the command must return only after completing the file and pass SHA-256
verification. IDM is not installed or measured in the hosted Linux runner.
Future experiments: larger files, controlled bandwidth/latency/loss and
interruption, external foreground client on a licensed Windows environment,
more repetitions and confidence intervals.

## 2 GiB interrupted transfer — CI 53057749603 (commit 37eaca1)

The Linux release binary downloaded 2,147,483,648 bytes in 24.751 seconds
from a synthetic loopback HTTP server, despite a deliberate connection cut.
It resumed 36,700,160 durable bytes (35 MiB) across two attempts, with eight
peak workers; output SHA-256 matched the expected digest. Raw results:
[stress](results/ci-53057749603-stress.json) and
[8 MiB comparison](results/ci-53057749603.json). The job failed the separate
format check, not the stress or runtime tests. This is a local synthetic
correctness and recovery result, not a WAN or IDM comparison.

## Concurrent load and foreground latency (ADR-049)

```sh
python benchmarks/multi_transfer.py --faylink target/release/faylink --tasks 10 --size-mib 2 --parallel 3 --rate-mib 4 --output target/benchmark-concurrent.json
```

The synthetic server runs on loopback, exposes distinct deterministic resources,
checks all ten output SHA-256 digests, measures wall time/payload throughput,
peak simultaneous HTTP requests, baseline and competing foreground request
latency (nearest-rank percentiles), and ping errors. GNU time records client
peak RSS/CPU where available. Request counts include probes and are not task
counts, the configured payload rate is not a wire-byte rate, and latency is not
a WAN or browser performance result. CI uploads the JSON separately. A local
harness smoke test using a synthetic client verifies the reporting path; real
engine measurements require the hosted release binary. Do not compare its
synthetic client result with Faylink or IDM.
