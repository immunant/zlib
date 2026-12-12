# zlib rewrite status

C reference `ahomescu/agent_prompt_v1` pinned at
`8a9077c7d85fc1cecea70f857829a66f3111c57f` (1.3.2.1-motley).
Test on Linux x86-64 only. Other targets require portability review and
remain unverified.

Built the isolated C reference. Static, shared, 64-bit and infcover tests
passed ([log](../build/reference/current/build.log)). Five [benchmark
harness](../bench/README.md) tests passed. The 20-configuration C-only
control passed 720 decompressions on the three commit inputs.

[Baseline](../bench/baseline/summary.json) over 132 workloads gave 0.99939×
runtime (95% CI 0.99916–0.99954×) and at most 1.03919× peak RSS, C vs C.
Use 32 pairs instead of 31 to balance the observed run-order effect.
Raw measurements and build metadata are in the baseline directory.

Next finish the matrix driver checks and confirm the balanced baseline.
No translation has begun. All Rust functionality, coverage, ABI checks,
differential testing and Rust benchmarks are pending. No known blockers.
