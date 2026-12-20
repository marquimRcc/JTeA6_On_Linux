# VIctory-xmem — Notas de Tuning RX 6750 XT 12GB (RDNA 2 / Wayland)

**Repositório:** `https://github.com/marquimRcc/JTeA6_On_Linux` (**Linux Only** — `main`)  
**Hardware:** AMD Radeon RX 6750 XT 12 GB (`0x73df`, RDNA 2 / `GFX10.3`), Core i5-12400F (6C/12T), 32 GB RAM, 2560x1440 @ 144 Hz (Regata OS 26 / KDE Plasma Wayland VRR).

## Configuração Validada (19/12/2026)

Comando aprovado:
```bash
/home/marcos/GTA6/VIctory-xmem/play.sh VICTORY_FSR=0 VICTORY_XESS=quality
```
*(Já salvo como padrão em `run.conf` — basta rodar `/home/marcos/GTA6/VIctory-xmem/play.sh`)*

### O que resolveu os problemas iniciais
1. **FPS travado em ~30 FPS:**
   - Substituído FSR 4 FP8 emulado via FP16 (lento em RDNA 2) por **Intel XeSS 3.0.2 (`DP4a` / INT8 nativo)** em `quality` + **AMD Frame Generation 3.1.6 Direct (`VICTORY_FIDELITYFX_FRAMEGEN=1`, `VICTORY_FIDELITYFX_FRAMEGEN_DIRECT=1`, `VICTORY_UI_PLANE=3840x2160`)**.
   - `VICTORY_FRAME_INTERVAL_MS=0` removeu a trava de 30 FPS do console.
   - `VICTORY_CROSS_QUEUE_JOIN=0` corrigiu o gargalo de submissão em CPU 6-core (i5-12400F).
   - `play.sh` sobe o governador da CPU para `performance` via `cpugovctl` durante o jogo.
2. **Qualidade visual & sombras estranhas ao entrar em ambientes:**
   - `VICTORY_BVH_BUILDER=1` + `VICTORY_HW_RT=1` reativou o Ray Tracing DXR 1.1 (antes desligado pelo `VICTORY_PRESET=medium`), eliminando o atraso de 250 ms do substituto `ambient` em locais escuros.
   - `VICTORY_MIP_DROP=0`, sombras `1536px` (`3 cascades`), volumétricos/árvores/folhagem no tier `3`.
3. **Wayland nativo + MangoHud:**
   - `GE-Proton11-19` (`winewayland.drv=b`) com `VICTORY_WAYLAND=1` e `VICTORY_PRESENT_MODE=mailbox`.
   - `play.sh` ativa `MANGOHUD=1` com o perfil do RegataOS (`~/.config/regataos-gcs/MangoHud.conf`).

## Teste Ultra Visual (19/12/2026) — Gargalo de VRAM/GPU
Comando testado:
```bash
/home/marcos/GTA6/VIctory-xmem/play.sh VICTORY_XESS=ultra-quality VICTORY_LOD_SCALE=1.0 VICTORY_SMALL_CULL=1.0 VICTORY_WORLD_DIST_SCALE=1.0 VICTORY_LOW_SHADOWS=2048
```
- **Resultado:** `17.9 FPS` base (`55.7 ms`) / `34 FPS` no MangoHud (FG 2×), `GPU 93–98%` (`51.9 ms`), **VRAM `10.9 / 11.0 GB (99%)`** (`Tex 1.8G`, `RT 2.4G`).
- **Conclusão:** `XeSS ultra-quality` (`1968x1106`) + sombras `2048px` + `LOD 1.0` com `HWRT` ativo satura a VRAM de 12 GB e limita a GPU.

## Testes Adicionais (19/12/2026) — Descartados
1. **Redução de sombras/volumétricos com HWRT (`VICTORY_XESS=quality VICTORY_LOW_SHADOWS=1280 VICTORY_SHADOW_CASCADES=2 VICTORY_VOLUMETRIC_QUALITY=2`):**
   - **Resultado:** Não fez diferença perceptível de FPS.
2. **Desligando Ray Tracing (`VICTORY_BVH_BUILDER=0 VICTORY_XESS=quality`):**
   - **Resultado:** Qualidade de imagem não ficou boa (perda visual sem RT).

---

## Otimizações Implementadas em 20/12/2026 (Bloco 1 + Bloco 2)

A partir da telemetria real de 20 minutos (`local/run/play-20261220-093922.log`, onde a RX 6750 XT rodou 100% GPU-bound a `18–21 FPS` base / `36–42 FPS` FG e o DirectStorage apresentou caudas `batch_p95 = 262–524 ms` por *starvation* de prioridade), foram aplicadas duas frentes de otimização específicas para **Linux + Core i5-12400F (6C/12T) + RDNA 2 (`GFX10_3`)**:

### Bloco 1 — Runtime Rust (`50b6168`)
1. **`DirectStorage` com prioridade normal automática em CPUs `<= 12` threads (`dstorage.rs`):**
   - Em vez de `THREAD_PRIORITY_LOWEST` (`-2`, mapeado para `nice +6` no Wine/Linux CFS), processadores com `<= 12` CPUs lógicas usam `0` (`THREAD_PRIORITY_NORMAL` / `nice 0`) por padrão, evitando preempção dos 3 workers pelas threads de render/submissão.
   - Override opcional: `VICTORY_DSTORAGE_PRIORITY=normal|below|lowest|-2..2`.
2. **`BCPack` decodificado em tiras (*strips*) de 256 blocos na L1 (`bcpack.rs`):**
   - Substitui `Vec` temporários no heap por decodificação em fatias de 256 blocos (buffer fixo de `8 KiB` na stack + anel `history` de 256 entradas na stack, zero alocações no heap), reduzindo pressão de cache L2/L3 e latência por lote do DirectStorage.
3. **`VICTORY_UPSCALER_PAUSE_RESET=1` (default `on` em `fidelityfx.rs` e `xess.rs`):**
   - Ao ficar `> 1s` sem executar o upscaler (menus, mapa, cutscenes 2D ou pausa), reinicia automaticamente a acumulação temporal no XeSS/FSR e propaga `reset = true` ao Frame Generation 3.1.6 Direct, eliminando *ghosting* na retomada.
4. **`VICTORY_WINDOW_CULL_BARRIER=1` (default `on` em `waits.rs` e `draw.rs`):**
   - Insere barreira UAV global (`COMPUTE_SHADER` → `ALL_COMMANDS | DRAW_INDIRECT`) após `CS_DistanceWindowEmissivesCulling` (`a1f6cdf8874960a9`), evitando cintilação/corrida em janelas emissivas distantes.
5. **Contadores `ListDrawCounts` alinhados a 64 bytes por `HostList` + Clamp de `Dispatch <= 65535` (`draw.rs`, `host.rs`):**
   - Acumula `draws`, `compute_dispatches`, `indirect_commands` e `work_commands` localmente por command list (sem *false sharing* entre threads de gravação) e descarrega uma única vez no `close()`/`Drop`, eliminando ~12.000 `fetch_add` atômicos globais por frame.

### Bloco 2 — Mesa 26.3.1 / RADV para RDNA 2 (`GFX10_3`) (`2930ef3`)
1. **`Selective PS Wave32` desbloqueado para `GFX10_3` (`patches/mesa.patch` / `radv_pipeline_graphics.c`):**
   - O *retry* automático em `Wave32` (`radv_fs_w32_retry_ctx`, controlado por `RADV_SELECTIVE_PS_W32`, ativo por padrão) para fragment shaders pesados (`>= 84 VGPRs` ou com *VGPR spilling*) estava restrito a `gfx_level >= GFX11`.
   - Como RDNA 2 (`GFX10_3`) possui suporte nativo completo a Wave32 no ACO/RADV, a guarda foi reduzida para `gfx_level >= GFX10_3`, aumentando a ocupação de ondas nos CUs da RX 6750 XT nos shaders de iluminação/materiais mais pesados.
   - `RADV_BUILD_ID` atualizado para `(8360c625e174771f9fa9eb8430fccc45872e79c4 ffad4e7c66e7ba9e)` e **100% dos pipelines pré-aquecidos** (`6686/6686` early native, `99924/99924` totais, `0` falhas) no cache `4a902afbcb5a0f02`.

### Knobs Úteis para Testes A/B Futuros
- Comparar `Wave32` seletivo ligado vs desligado: `RADV_SELECTIVE_PS_W32=0 /home/marcos/GTA6/VIctory-xmem/play.sh`
- Testar 6 threads de gravação (1 por core físico do i5-12400F): `/home/marcos/GTA6/VIctory-xmem/play.sh VICTORY_RECORDING_THREADS=6`
- Testar orçamento maior de VRAM reportada ao título: `/home/marcos/GTA6/VIctory-xmem/play.sh VICTORY_TITLE_VRAM_MB=2560`

---

## Otimizações Portadas do `VIne-xmem` (`feat/forge-rdna4`) em 20/12/2026 (Zero Rewarm)

Após a telemetria real das sessões `14:42`/`14:50` mostrar que `dstorage` em `priority=0` (`nice 0`) adicionava **+4.7 ms de `preparing_ms`** no Linux/Wine (pois o `wineserver` trava prioridades positivas em `nice 0` sem `CAP_SYS_NICE`), revertemos essa decisão e portamos os estágios de maior impacto validados pelo `VIne-xmem` em CPUs `<= 12T` + DDR4:

1. **Reversão + Ajuste `DirectStorage` (`dstorage.rs`):** `<= 12T` agora usa **`2` workers em `THREAD_PRIORITY_IDLE` (`-15` / Linux `nice +19`)** por padrão (`VICTORY_DSTORAGE_PRIORITY=idle|normal|below|lowest|-15|-2..2`).
2. **Escalonamento `<= 12T` + eliminação de *busy-spins* (`cores.rs`, `list/thin.rs`, `texture/ahead.rs`, `texture/pass.rs`, `apu.rs`, `dsp.rs`):**
   - `cores::constrained_cpu()` (`<= 12T`), `list::thin` em `4` workers, `uploads ahead` em `2` workers, `apu` em `2` workers e prioridade de fundo adaptativa (`nice +19`).
   - Substituídos os loops `yield_now()` em `apu.rs` e `dsp.rs` por `Condvar`.
3. **Stage 2 — `Staging::done_once` + throttle DDR4 (`texture.rs`, `host.rs`, `draw.rs`):**
   - Flag lock-free `Staging::done_once` para `victory-submit` pular texturas `once` já prontas e retorno antecipado em `refresh_front` vazio.
   - `RECHECK_FRAMES` (`[8, 24, 80, 240, 1200]`, steady `2400`) e `AUDIT_FRAMES` (`120 → 1200`) para reduzir tráfego repetido em RAM.
4. **Stage 10 — `um::touches_wc()` (`um.rs`, `um/residency.rs`, `texture.rs`, `host.rs`, `dstorage.rs`):**
   - Exclui réplicas em RAM cacheada (`residency::COPIED`) de `VRAM_PTES` nos 6 pontos de leitura WC da CPU (com ordenação `COPIED` antes de `mark_vram`/`placed(..., true)` e depois de `placed(..., false)`), eliminando leituras falsas *write-combined*.

**Validação:** `PKG=victory ./build.sh build` OK (zero erros, zero avisos novos), `victory-hle` `41/41` OK, `victory-gpu` `11/11` OK. Sem alteração de `RADV_BUILD_ID` (zero rewarm necessário).

### Resultados em Jogo (20/12/2026 — RX 6750 XT 12 GB + i5-12400F, `1440p` XeSS Quality + HWRT + Direct FG 2×)

| Cena | Print | FPS Base (`frame_ms`) | MangoHud (FG 2×) | 1% / 0.1% Low | `GPU Busy` / `Idle` | `SUBMIT` (`Trn` / `Prep`) | Draws | VRAM / RAM |
|---|---|---:|---:|---:|---|---:|---:|---|
| Píer / moto (fim de tarde) | [pier](docs/screenshots/2026-12-20-pier-rx6750xt-47fps-fg.jpg) | **23.2** (`43.1 ms`) | **47 FPS** | `16.7 / 14.3` | `100%` (`43.1 / 0.0 ms`) | `8.1 ms` (`5.1 / 3.0`) | `5.777` | `10.5/11.0G` / `16.2G` |
| Água / pôr do sol (RT) | [water](docs/screenshots/2026-12-20-water-rt-rx6750xt-50fps-fg.jpg) | **25.6** (`39.1 ms`) | **50 FPS** | `17.2 / 14.8` | `100%` (`39.1 / 0.0 ms`) | `9.9 ms` (`6.5 / 3.4`) | `4.317` | `10.5/11.0G` / `16.1G` |

- **`0 hitch`**, `GPU 100%` (`Idle 0.0 ms`), `Prep` despencou de **`14.1 ms`** (sessões `14:42`/`14:50` com `dstorage prio=0`) para **`3.0–3.4 ms`** com o port do `VIne-xmem` (`feat/forge-rdna4`) + `dstorage -15` (`nice +19`).
