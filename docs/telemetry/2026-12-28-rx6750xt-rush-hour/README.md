# PengVIn 0.3.3 — Benchmark A/B Rush Hour (RX 6750 XT 12 GB + i5-12400F 6C/12T)

**Data:** 2026-12-28  
**SO / Kernel:** Regata OS 26 (`7.0.10-lp160.20-default`)  
**GPU / Driver:** AMD Radeon RX 6750 XT 12 GB (`radv library 32d8ec7c1db6a5faa8b72e92cc93...`)  
**CPU:** Intel Core i5-12400F (6C/12T)  
**Saída:** `2560×1440` (Frame Generation suspenso automaticamente pelo benchmark via `dev.benchmark_allow_fg = false`; em gameplay normal o **XeFG 2×** roda ativo em `100%` dos quadros reais).

## Comparação Direta A/B (Base sem FG)

| Métrica | Antes (`xess:balanced` `1504×832` / `affinity=split` / `fast_sim=false`) | Depois (`xess:quality` `1696×960` / `affinity=all` / `fast_sim=true`) | Evolução |
| :--- | :---: | :---: | :---: |
| **Median FPS** | `26.8` | **`28.1`** | **+4.9%** |
| **Average FPS** | `26.0` | **`27.3`** | **+5.0%** |
| **1% Low FPS** | `16.3` | **`17.3`** | **+6.1%** |
| **Frames > 50 ms** | `253` | **`123`** | **−51.4%** |
| **Frames > 100 ms** | `0` | **`0`** | Mantido |
| **P99 Frame time** | `58.0 ms` | **`54.4 ms`** | **−3.6 ms** |
| **Max Frame time** | `77.4 ms` | **`66.4 ms`** | **−11.0 ms (−14.2%)** |
| **Sim to Present** | `57.0 ms` | **`55.1 ms`** | **−1.9 ms** |
| **CPU busy (avg / p95)** | `37.6 ms` / `50.1 ms` | **`35.7 ms` / `46.8 ms`** | **−1.9 ms / −3.3 ms** |
| **GPU busy (avg / p95)** | `23.1 ms` / `26.5 ms` | **`20.4 ms` / `23.2 ms`** | **−2.7 ms / −3.3 ms** |
| **Peak VRAM** | `9.8 GiB` | **`10.2 GiB`** | +0.4 GiB (folga ~1.8 GiB) |
| **Driving (med / 1% / worst)** | `25.9` / `17.1` / `63.5 ms` | **`27.6` / `18.0` / `60.9 ms`** | **+1.7 FPS** |
| **Combat (med / 1% / worst)** | `25.5` / `16.9` / `63.4 ms` | **`29.5` / `18.1` / `57.1 ms`** | **+4.0 FPS (+15.7%)** |
| **C4** | `29.7 fps` | **`33.9 fps`** | **+4.2 FPS (+14.1%)** |
| **Escape** | `26.4 fps` | **`26.8 fps`** | **+0.4 FPS** |

## Screenshots
- **Antes:** `rush-hour-before-balanced-split.jpg`
- **Depois:** `rush-hour-after-quality-all-fastsim.jpg`
