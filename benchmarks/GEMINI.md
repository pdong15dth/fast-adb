# benchmarks/
> L2 | Parent: ../GEMINI.md
Member list
run_comparison.ps1: Automated PowerShell suite running Part 0 (17 live 1:1 parity smoke checks), Part 1 (19-operation × 3-mode fair micro-benchmark: same-output rows, old/new interleaved per iteration, 30+ iterations, screen reset, resolution-normalized swipe), Part 1B (cold-start daemon/agent overhead), and Part 2/3 (8-step Android Settings visual AI Agent race with settle delays + split-screen `ffmpeg` proof video).
parity_results.json: Live 1:1 feature parity smoke-test results (latest LDPlayer fair run).
micro_results.json: Raw 3-mode micro-benchmark timings and throughput metrics exported by `fast-adb bench --json-out`.
benchmark_results.json: Combined structured output of parity checks, micro-benchmark metrics, cold-start timings, and 8-step visual workflow timings.
benchmark_report.md: Human-readable fair comparison report linking the proof video and documenting scenarios, timings, parity status, same-output notes, and cold-start.
comparison_old_vs_new.mp4: Side-by-side H.264 proof video showing Old (`adb.exe`) vs New (`fast-adb`) executing the same 8-step Settings workflow with live stopwatches and completion banners.
workflow_old_adb.mp4: Raw 1280x720 screen recording of stock `adb.exe` executing the 8-step Settings workflow.
workflow_fast_adb.mp4: Raw 1280x720 screen recording of `fast-adb` executing the 8-step Settings workflow.
results/SUMMARY.md: Cross-device summary (LDPlayer, Android Studio AVD Pixel 8, vivo V2502DA) with parity, visual-race totals, micro-benchmark highlights, and embedded videos.
results/ldplayer/, results/avd-pixel8/, results/vivo-v2502da/: Per-device benchmark outputs (`benchmark_report.md`, `benchmark_results.json`, `micro_results.json`, `parity_results.json`, combined video, and raw old/new video pair).
[PROTOCOL]: Update this header on change, then check GEMINI.md
