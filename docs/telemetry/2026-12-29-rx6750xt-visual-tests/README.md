# PengVIn 0.3.3 — Testes Visuais & Decisão de Baseline (RX 6750 XT 12 GB + i5-12400F 6C/12T)

**Data:** 2026-12-29  
**SO / Kernel:** Regata OS 26 (`7.0.10-lp160.20-default`)  
**GPU / CPU:** AMD Radeon RX 6750 XT 12 GB (RADV NAVI22) + Intel Core i5-12400F (6C/12T)  
**Branch:** `docs/pengvin-2026-12-27-rx6750xt-telemetry`

## 1. Teste `AMD Ray Regeneration` + `fog_smoothing = "full"` + `sharp_sun_shadows` + `window_glass` + `car_paint`

**Resultado:** **Descartado (regressão visual e de FPS).**

### Gameplay Livre com XeFG 2×
| Métrica | Baseline (`28/12 23:42`, `rr=off`, `fog=filter`, `tree=1`) | Teste Visual (`29/12 10:06`, `rr=on`, `fog=full`, `tree=2`) | Diferença |
| :--- | :---: | :---: | :---: |
| **Shown FPS (mediana)** | **`76.9 FPS`** | `56.6 FPS` | **−20.3 FPS (−26.4%)** |
| **Shown FPS (média)** | **`74.9 FPS`** | `57.6 FPS` | **−17.3 FPS** |
| **10% piores janelas (`p10`)** | **`64.6 FPS`** | `46.2 FPS` | **−18.4 FPS** |
| **`overrun_ms` médio** | **`7.33 ms`** | `10.34 ms` | **+3.01 ms** |
| **Erros / Crashes** | `0` | `0` | — |

### Diagnóstico Confirmado no Log (`20261229-100647-7629.log`)
- O **AMD Ray Regeneration** operou em **`848×480`** (metade da resolução interna `1696×960`) em 3 partes (`indirect light`, `reflections`, `glass reflections`), justificando a melhoria visual pouco perceptível.
- A remoção de ruído da luz indireta e `light in thin surfaces cleared by the title's mask` escureceram cenas noturnas e ambientes fechados (gamma permaneceu no padrão `15`).
- O custo combinado derrubou ~20 FPS exibidos em jogo aberto.

## 2. Teste Isolado `tree_lod_distance = 2` (Passo 1)

**Resultado:** **Descartado (regressão de CPU no Rush Hour).**

### Rush Hour Oficial (base sem FG)
| Métrica | Baseline (`50cca728...`, `tree=1`) | Passo 1 (`5af50e30...`, `tree=2`) | Diferença |
| :--- | :---: | :---: | :---: |
| **Mean FPS** | **`27.33`** | `25.59` | **−1.74 FPS (−6.4%)** |
| **Median Frame Time** | **`35.53 ms` (`28.1 FPS`)** | `37.86 ms` (`26.4 FPS`) | **+2.33 ms** |
| **1% Low FPS** | **`17.26`** | `16.32` | **−0.94 FPS** |
| **0.1% Low FPS** | **`15.62`** | `15.15` | **−0.47 FPS** |
| **P99 Frame Time** | **`54.44 ms`** | `58.25 ms` | **+3.81 ms** |
| **Max Frame Time** | **`66.40 ms`** | `67.87 ms` | **+1.47 ms** |

**Motivo:** o i5-12400F (6C/12T) já opera no limite de CPU no Rush Hour; aumentar `tree_lod_distance` eleva o número de draw calls de árvores distantes.

## 3. Configuração Ideal Definitiva Restaurada (`local/config.toml`)
```toml
[title]
skip_bink = "intro"
first_person = true
menu = true
fast_simulation = true
affinity = "all"

[display]
output = "2560x1440"
fullscreen = true
frame_start = "present_timed"
frame_latency = 2
upscaler = "xess"
upscaler_quality = "quality"
frame_generation = "xefg"
xefg_async = true
frame_catch_up = true
fast_shaders = true
fog_smoothing = "filter"
```
- `ray_regeneration = false`, `tree_lod_distance = 1`, `sharp_sun_shadows = false`.
- **Desempenho confirmado:** **`28.1 FPS` mediano base no Rush Hour** e **`~76.9 FPS` mediano com XeFG 2× em gameplay livre** (`10.2 GiB` pico VRAM nos 12 GB da RX 6750 XT).
