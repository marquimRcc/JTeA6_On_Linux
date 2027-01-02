# PengVIn 0.3.4 — Build Isolado RegataOS 26 (RX 6750 XT 12 GB + i5-12400F)

- **Base Radicle:** `058be653545437f0c6d7f0a0dffa03e47b9b873f` (`PengVIn 0.3.4`, `2027-01-02`)
- **Branch GitHub:** `feat/pengvin-0.3.4-rx6750xt` (`https://github.com/marquimRcc/JTeA6_On_Linux.git`)
- **Diretório Isolado:** `/home/marcos/GTA6/PengVIn-0.3.4` (dados/cache/driver/saves em `/home/marcos/GTA6/PengVIn-0.3.4/local`)
- **Fallback 0.3.3 Intacto:** `/home/marcos/GTA6/PengVIn` (HEAD `519e556b`)
- **Fallback VIctory-xmem Intacto:** `/home/marcos/GTA6/VIctory-xmem` (HEAD `cf20c36`)

## Patches RX 6750 XT / RDNA 2 / KDE Wayland Integrados
- [x] `glslang-16.3: const uintBitsToFloat -> literais IEEE-754 bit-exatos`
- [x] `cb82e01f: Pack shared render targets em blocos 64 MiB best-fit (economia VRAM 12 GB)`
- [x] `e088efe1: Evitar texturas piscando pretas por 1 frame aguardando 1o upload GPU`
- [x] `62369959: RDNA 2 lock-free slot-map fast path (limpeza de slots sem lock)`

## Patches Avaliados e Pulados/Revertidos com Segurança
- [ ] `9bfbeaa8 (conflito de merge com base 0.3.4)`
- [ ] `453dd075 (conflito de merge com base 0.3.4)`
- [ ] `a3acfb73 (conflito de merge com base 0.3.4)`

## Como Iniciar Manualmente
```bash
/home/marcos/GTA6/PengVIn-0.3.4/play-pengvin-034.sh
```
