# PengVIn 0.3.3 — Build Isolado RegataOS 26 (RX 6750 XT 12 GB + i5-12400F)

- **Base Radicle:** `868b0c824a88fde6517187d9b02a0397a2e3ffbc` (`PengVIn 0.3.3 hotfix`)
- **Branch GitHub:** `feat/pengvin-0.3.3-rx6750xt` (`https://github.com/marquimRcc/JTeA6_On_Linux.git`)
- **Diretório Isolado:** `/home/marcos/GTA6/PengVIn` (dados/cache/driver/saves em `/home/marcos/GTA6/PengVIn/local`)
- **Fallback Intacto:** `/home/marcos/GTA6/VIctory-xmem` (HEAD `cf20c36`, zero arquivos alterados)

## Patches RX 6750 XT / RDNA 2 / KDE Wayland Integrados
- [x] `62369959: RDNA 2 lock-free slot-map fast path (limpeza de slots sem lock)`
- [x] `a3acfb73: KDE Plasma Wayland Direct Scanout 100% com perfil ICC (RegataOS)`
- [x] `453dd075: RX 6750 XT Let page hides wait (+1.4% FPS medido em Navi 22)`

## Patches Avaliados e Revertidos por Requererem APIs `unstable`
- [ ] `eb38a76e (conflito com 0.3.3 estável — requer branch unstable)`

## Como Iniciar Manualmente Depois
```bash
/home/marcos/GTA6/PengVIn/play-pengvin.sh
```
