# HANDOFF — JTeA6_On_Linux (AMD RDNA 2 / Mesa RADV `xmem` / Linux)

**Última atualização:** 2026-12-20 (**Concluído — Blocos 1 e 2 implementados, testados, aquecidos e enviados ao GitHub**)  
**Repositório GitHub (`origin`):** `https://github.com/marquimRcc/JTeA6_On_Linux.git` (**Linux Only**)  
**Diretório local:** `/home/marcos/GTA6/VIctory-xmem`  
**Branch principal:** `main` (sincronizada com `origin/main`)  
**Hardware alvo validado:** Regata OS 26 (Linux Kernel `7.0.10-lp160.20-default`, KDE Wayland 144 Hz VRR), Intel Core i5-12400F (6C/12T), 32 GB RAM, AMD Radeon RX 6750 XT 12 GB (`0x73df`, Navi 22 / RDNA 2 `GFX10_3`).

---

## 1. Diagnóstico Confirmado (Código + Sessão Real `play-20261220-093922.log`)
1. **Gargalo médio em jogo aberto (`1440p` + `XeSS Quality` + `HWRT=1` + `Direct FG 3.1.6`):**
   - `stats: clock` = **`busy_percent=100.0`, `idle_ms=0.0`** (`18–21 FPS` base / `36–42 FPS` FG, `0` erros, `0` perdas de HWRT). 100% GPU-bound na RX 6750 XT.
2. **Starvation do DirectStorage em 12 threads confirmado no log:**
   - `workers=3 priority=-2` (`nice +6` no Wine) causou `batch_p95 = 262–524 ms` e `oldest_batch_max_ms = 287–361 ms` mesmo com `busy_workers = 0.50`.
3. **Trava `GFX11+` no `patches/mesa.patch` que excluía RDNA 2 (`GFX10_3`):**
   - `radv_fs_w32_retry_ctx` (`Selective PS Wave32` para fragment shaders pesados `>= 84 VGPRs` ou com spill) estava em `compiler_info->ac->gfx_level >= GFX11`, embora `GFX10_3` execute Wave32 nativamente no ACO/RADV.
4. **O que foi descartado por já existir/ser superado no `VIctory-xmem`:**
   - `PACK_COPIES` (`xmem` mantém 74.967 buffers *in-place*; `copy_mb=0.10 MB/f` + `shadow/staging_pool.rs` 256 KiB).
   - `HEAP_PASS_HELPERS` / `VIEW_STRIPES` / `STAGED_EXIT_RETURN` (superados por descritores `V#`/`T#` diretos no `HostHeap`; `heap_buffer_ms=0.0`).
   - `Mip handles` off-submit (já coberto por `texture/pass.rs` + `texture/ahead.rs`; `texture_ms=0.0`).
   - `Safe AMD Fast-FP 0x19` Windows (já coberto nativamente por pontes `RADV.alu` + `has_ffmaz_no_denorms >= GFX10_3` no ACO).
   - `PROXY_HUDLESS_RING=4` (não usado com `VICTORY_FIDELITYFX_FRAMEGEN_DIRECT=1`) e `CLANCY_RECORD_PRIORITY` (prioridades positivas no Wine sem `CAP_SYS_NICE` ficam em `nice 0`).

---

## 2. Checklist Concluído (Bloco 1 e Bloco 2)

### Repositório e Identidade Linux
- [x] **1.1 Repositório Git Linux (`JTeA6_On_Linux`):** `origin` apontando para `https://github.com/marquimRcc/JTeA6_On_Linux.git`, remote antigo renomeado para `upstream-dead`, backup local em `archive-upstream-bc754df`, `README.md` + descrição/tópicos GitHub explícitos para **Linux Only** (`38b84a8`).

### Bloco 1 — Rust Runtime (`50b6168`)
- [x] **1.2 `DirectStorage` prioridade automática (`<= 12` threads → `0` / `nice 0`):** implementado em `crates/victory-hle/src/modules/dstorage.rs` (`worker_priority_for` + teste unitário; aceita `VICTORY_DSTORAGE_PRIORITY=normal|below|lowest|-2..2`).
- [x] **1.3 `BCPack` em tiras (*strips*) de 256 blocos em buffer fixo de 8 KiB na L1 (zero heap alloc):** implementado em `crates/victory-formats/src/bcpack.rs` (`STRIP_BLOCKS = 256`, `ScalarLanes` + `Lanes` AVX2 + anel `history` na stack + teste `strip_decoding_matches_whole_buffer_across_256_block_boundaries`).
- [x] **1.4 `UPSCALER_PAUSE_RESET` (> 1s sem uso reinicia histórico XeSS/FSR + FrameGen):** implementado em `crates/victory-hle/src/modules/{fidelityfx,xess}.rs` (`VICTORY_UPSCALER_PAUSE_RESET`, default `on`, propaga `fg_inputs.reset = true` ao FrameGen 3.1.6 Direct).
- [x] **1.5 `WINDOW_CULL_BARRIER` (`CS_DistanceWindowEmissivesCulling` `a1f6cdf8874960a9`):** implementado em `crates/victory-gpu/src/{waits,draw}.rs` (`COMPUTE_TO_ALL_AND_INDIRECT_UAV`, `VICTORY_WINDOW_CULL_BARRIER`, default `on`).
- [x] **1.6 `ListDrawCounts` (`#[repr(align(64))]` por `HostList`) + Clamp de `Dispatch` direto `<= 65.535`:** implementado em `crates/victory-gpu/src/{draw,host}.rs`.
- [x] **1.7 Validação de testes Bloco 1:** `193/193` testes aprovados (`victory-formats` 89/89, `victory-core` 49/49, Wine + RX 6750 XT `dstorage` 25/25, `fidelityfx` 7/7, `xess` 5/5, `draw` 17/17, `waits` 1/1) + `xtask policy --staged` OK.

### Bloco 2 — Mesa 26.3.1 / RADV para RDNA 2 (`GFX10_3`) (`2930ef3`)
- [x] **2.1 Habilitar `Selective PS Wave32` em `GFX10_3` (`patches/mesa.patch`):** `deps/mesa/src/amd/vulkan/radv_pipeline_graphics.c` alterado de `>= GFX11` para `>= GFX10_3`, `./tools/patch.sh mesa` executado, `RADV_BUILD_ID=(8360c625e174771f9fa9eb8430fccc45872e79c4 ffad4e7c66e7ba9e)` atualizado em `setup.sh` e `./setup.sh mesa` compilado com sucesso.
- [x] **2.2 Validação Unified Memory + Build `victory.exe` + Warm completo:**
  - Teste GPU `um::tests::pages_move_between_ram_and_card_with_their_bytes` na RX 6750 XT: **1/1 OK**.
  - `PKG=victory ./build.sh build` concluído (`victory.source` sincronizado com `HEAD`).
  - `./run.sh warm` concluído: **`6686/6686` early native pipelines e `99924/99924` pipelines totais em disco (`0` falhas)** na chave de cache `4a902afbcb5a0f02`.
- [x] **2.3 Documentação (`NOTES-RX6750XT.md` + `HANDOFF.md`), merge na `main` e push para `origin/main`.**

### Bloco 3 — Port `VIne-xmem` (`feat/forge-rdna4`) para `<= 12T` + DDR4 + Reversão `dstorage` (20/12/2026)
- [x] **3.1 Reversão `dstorage prio=0` → `-15` (`nice +19`) + `2` workers em `<= 12T`** (`dstorage.rs`), eliminando a disputa de CPU com `victory-submit` (+4.7 ms de `preparing_ms` observado nos logs `14:42`/`14:50`).
- [x] **3.2 Stages 1 & 4 (`cores.rs`, `list/thin.rs`, `texture/{ahead,pass}.rs`, `apu.rs`, `dsp.rs`):** `constrained_cpu()`, `list::thin` = `4w`, `uploads ahead` = `2w`, `apu` = `2w`, prioridades `idle` e `Condvar` substituindo *busy-spins* (`yield_now`).
- [x] **3.3 Stage 2 (`texture.rs`, `host.rs`, `draw.rs`):** `Staging::done_once` lock-free, retorno antecipado em `refresh_front` vazio, `RECHECK_FRAMES` e `AUDIT_FRAMES` `120 → 1200`.
- [x] **3.4 Stage 10 (`um.rs`, `um/residency.rs`, `texture.rs`, `host.rs`, `dstorage.rs`):** `um::touches_wc()` excluindo réplicas `residency::COPIED` de `VRAM_PTES` + fix de ordenação `COPIED`/`VRAM_PTES`.
- [x] **3.5 Build & Testes:** `PKG=victory ./build.sh build` OK (zero rewarm), `victory-hle` `41/41` OK, `victory-gpu` `11/11` OK.
- [x] **3.6 Evidência em Jogo (20/12/2026):** `0 hitch`, `GPU 100%` (`Idle 0.0 ms`), `Prep` caiu de `14.1 ms` para `3.0–3.4 ms` — **47 FPS FG** (`23.2` base) no píer (`docs/screenshots/2026-12-20-pier-rx6750xt-47fps-fg.jpg`) e **50 FPS FG** (`25.6` base) na água com RT (`docs/screenshots/2026-12-20-water-rt-rx6750xt-50fps-fg.jpg`).

---

## 3. Como Jogar e Validar Agora
```bash
/home/marcos/GTA6/VIctory-xmem/play.sh
```
O que observar no novo log em `local/run/play-*.log`:
- `dstorage`: confirmar `priority=0` e queda expressiva de `batch_p95` e `oldest_batch_max_ms`.
- `stats: clock` / MangoHud: comparar FPS base e frametime em áreas abertas com `Selective PS Wave32` ativo (`RADV_SELECTIVE_PS_W32=0` permite teste A/B sem recompilar).

---

## 4. Próximos Candidatos Opcionais (Bloco 3 Futuro)
1. **Passe RCAS pós-XeSS:** aplicar `VICTORY_FSR_SHARPNESS` (ex.: `0.35` definido no `run.conf`) também quando `VICTORY_XESS` estiver ativo (hoje `VICTORY_FSR_SHARPNESS` só atua no caminho FSR).
2. **Teste A/B de `VICTORY_RECORDING_THREADS=6`** no i5-12400F (alinhar 1 thread de gravação D3D12 por núcleo físico).
3. **Avaliar `can_defer_rb_flush` para `GFX10_3` no RADV** caso surjam gargalos de sincronização RB/CB em cenas com muitos render targets pequenos (requer teste isolado de estabilidade visual em Navi 22).
