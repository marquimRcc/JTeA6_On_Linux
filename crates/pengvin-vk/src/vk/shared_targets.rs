use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use super::context::VkContext;
use super::ffi::*;
use crate::um::SectionPage;

pengvin_core::switch!(SHARE_TARGETS = "dev.gpu.share_targets", NvidiaAndNvk, Launch,
    "Render targets the title puts on the same pages of its transient pool share card memory too, on cards under 11 GiB, under 13 GiB on NVK, and under 20 GiB at 4K.");
pengvin_core::switch!(SHARE_STORAGE = "dev.gpu.share_storage", NvidiaAndNvk, Launch,
    "Where render targets share card memory, the transient pool's compute textures do too.");
pengvin_core::switch!(SHARE_ANY_CARD = "dev.gpu.share_any_card", Never, Launch,
    "Shares the transient pool's card memory on any card and at any resolution.");

pengvin_core::switch!(SHARE_COMPRESSED = "dev.gpu.share_compressed", NvidiaAndNvk, Launch,
    "Compresses the render targets that share the transient pool's card memory, where NVK can.");

const VK_STRUCTURE_TYPE_MEMORY_COMPRESSED_IMAGES_PENGVIN: VkStructureType = 1_000_999_031;

#[repr(C)]
struct VkMemoryCompressedImagesPENGVIN {
    s_type: VkStructureType,
    next: *const std::ffi::c_void,
}

const PAGE: u64 = 64 << 10;
/// Backing-block granularity. At 128 MiB the occupied union (about 688 MiB at 1440p) always
/// needs a sixth block (768 MiB held); at 64 MiB the same union fits in 704 MiB held.
const BLOCK: u64 = 64 << 20;
const SMALL_CARD: u64 = 11 << 30;
const SMALL_CARD_NVK: u64 = 13 << 30;
const CARD_AT_4K: u64 = 20 << 30;
const PIXELS_4K: u64 = 3200 * 1800;

const HDR: [u32; 5] = [1, 2, 9, 10, 26];
const KEPT_APART: [u32; 3] = [26, 33, 34];

static ON: OnceLock<bool> = OnceLock::new();
static STATE: Mutex<State> = Mutex::new(State { plan: 0, blocks: Vec::new() });
static MADE: AtomicU64 = AtomicU64::new(0);
static PLANNED_AT: AtomicU64 = AtomicU64::new(0);
static NEXT: AtomicU64 = AtomicU64::new(1);
const PLAN_AFTER: u64 = 32;

struct State {
    plan: u64,
    blocks: Vec<Block>,
}

pub fn target_made() {
    MADE.fetch_add(1, Ordering::Relaxed);
}

pub fn plan_due() -> bool {
    let made = MADE.load(Ordering::Relaxed);
    let at = PLANNED_AT.load(Ordering::Relaxed);
    made >= at + PLAN_AFTER && PLANNED_AT.compare_exchange(at, made, Ordering::Relaxed, Ordering::Relaxed).is_ok()
}

pub fn any() -> bool {
    ON.get().is_some_and(|on| *on)
}

pub fn on(ctx: &VkContext) -> bool {
    *ON.get_or_init(|| {
        if SHARE_ANY_CARD.on() {
            return true;
        }
        if !SHARE_TARGETS.on() {
            return false;
        }
        let memory = &ctx.memory_properties;
        let heaps = &memory.memoryHeaps[..memory.memoryHeapCount as usize];
        let card = heaps.iter().filter(|heap| heap.flags & VK_MEMORY_HEAP_DEVICE_LOCAL_BIT != 0).map(|heap| heap.size).max().unwrap_or(0);
        let output = crate::frame::output();
        let on = shares(card, output, ctx.driver_id == VK_DRIVER_ID_MESA_NVK);
        tracing::info!(on, card_mb = card >> 20, ?output, "render targets of the title's transient pool share card memory");
        on
    })
}

fn shares(card: u64, output: Option<(u32, u32)>, nvk: bool) -> bool {
    let pixels = output.map_or(0, |(width, height)| u64::from(width) * u64::from(height));
    let small = if nvk { SMALL_CARD_NVK } else { SMALL_CARD };
    card < small || card < CARD_AT_4K && pixels >= PIXELS_4K
}

pub fn storage_too() -> bool {
    SHARE_STORAGE.on()
}

pub fn kept_apart(dxgi: u32) -> bool {
    KEPT_APART.contains(&dxgi)
}

pub struct Member {
    under: Vec<SectionPage>,
    bytes: u64,
    dxgi: u32,
}

impl Member {
    pub fn new(mut under: Vec<SectionPage>, bytes: u64, dxgi: u32) -> Self {
        under.sort_unstable_by_key(|u| u.page);
        Self { under, bytes, dxgi }
    }

    fn common(&self, other: &Self) -> u64 {
        let (mut a, mut b) = (self.under.as_slice(), other.under.as_slice());
        let mut bytes = 0;
        while let (Some(x), Some(y)) = (a.first(), b.first()) {
            match x.page.cmp(&y.page) {
                std::cmp::Ordering::Less => a = &a[1..],
                std::cmp::Ordering::Greater => b = &b[1..],
                std::cmp::Ordering::Equal => {
                    bytes += u64::from(x.to.min(y.to).saturating_sub(x.from.max(y.from)));
                    a = &a[1..];
                    b = &b[1..];
                }
            }
        }
        bytes
    }

    fn may_overlap(&self, size: u64, other: &Self, other_size: u64) -> u64 {
        let common = self.common(other);
        let hdr = self.dxgi != other.dxgi && HDR.contains(&self.dxgi) && HDR.contains(&other.dxgi);
        if common == 0 || hdr && (self.bytes != other.bytes || common < self.bytes) {
            return 0;
        }
        let scaled = |bytes: u64, size: u64| (u128::from(common.min(bytes)) * u128::from(size) / u128::from(bytes.max(1))) as u64;
        scaled(self.bytes, size).min(scaled(other.bytes, other_size))
    }
}

struct Placed {
    va: u64,
    id: u64,
    from: u64,
    to: u64,
    member: Arc<Member>,
    planned: u64,
    waits: bool,
}

struct Block {
    ctx: &'static VkContext,
    memory: VkDeviceMemory,
    kind: u32,
    size: u64,
    placed: Vec<Placed>,
    idle: bool,
}

impl Drop for Block {
    fn drop(&mut self) {
        unsafe { (self.ctx.dev.free_memory)(self.ctx.device, self.memory, std::ptr::null()) };
    }
}

pub struct Share {
    pub memory: VkDeviceMemory,
    pub offset: u64,
    id: u64,
}

impl Drop for Share {
    fn drop(&mut self) {
        let mut state = state();
        let plan = state.plan;
        let Some(index) = state.blocks.iter().position(|block| block.memory == self.memory) else {
            return;
        };
        let block = &mut state.blocks[index];
        block.idle = false;
        let placed = &mut block.placed;
        placed.retain_mut(|placed| {
            placed.waits |= placed.id == self.id;
            placed.id != self.id || placed.planned == plan
        });
        let empty = placed.is_empty().then(|| state.blocks.swap_remove(index));
        drop(state);
        drop(empty);
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Held {
    pub images: u64,
    pub asked: u64,
    pub blocks: u64,
    pub occupied: u64,
    pub unclaimed: u64,
}

pub fn held() -> Held {
    let mut held = Held::default();
    let mut spans = Vec::new();
    for block in &state().blocks {
        held.blocks += block.size;
        spans.clear();
        for image in block.placed.iter().filter(|p| !p.waits) {
            held.images += 1;
            held.asked += image.to - image.from;
            spans.push((image.from, image.to));
        }
        if spans.is_empty() {
            held.unclaimed += block.size;
        }
        spans.sort_unstable();
        let mut end = 0;
        for &(from, to) in &spans {
            held.occupied += to.saturating_sub(end.max(from));
            end = end.max(to);
        }
    }
    held
}

pub fn return_unclaimed() -> u64 {
    let Ok(mut state) = STATE.try_lock() else { return 0 };
    let gone: Vec<_> = state.blocks.extract_if(.., |block| {
        let empty = block.placed.iter().all(|p| p.waits);
        std::mem::replace(&mut block.idle, empty) && empty
    }).collect();
    drop(state);
    gone.iter().map(|block| block.size).sum()
}

fn state() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

fn lowest(size: u64, align: u64, room: u64, placed: &[Placed], may: impl Fn(&Placed) -> u64) -> Option<u64> {
    let mut taken: Vec<(u64, u64)> = placed
        .iter()
        .filter_map(|p| {
            let overlap = may(p);
            (overlap < size && overlap < p.to - p.from).then(|| ((p.from + overlap + 1).saturating_sub(size), p.to - overlap))
        })
        .collect();
    taken.sort_unstable();
    let mut at = 0u64;
    for (start, end) in taken {
        if at < start {
            break;
        }
        if at < end {
            at = end.next_multiple_of(align);
        }
    }
    (at + size <= room).then_some(at)
}

pub struct Wanted {
    pub va: u64,
    pub needs: VkMemoryRequirements,
    pub member: Member,
}

impl Wanted {
    fn size(&self) -> u64 {
        self.needs.size.next_multiple_of(PAGE)
    }
}

pub fn plan(ctx: &'static VkContext, mut wanted: Vec<Wanted>) {
    wanted.sort_by_cached_key(|one| (one.member.under.first().map(|under| under.page), std::cmp::Reverse(one.size())));
    let mut state = state();
    state.plan += 1;
    for block in &mut state.blocks {
        block.placed.retain(|placed| !placed.waits);
    }
    let gone: Vec<Block> = state.blocks.extract_if(.., |block| block.placed.is_empty()).collect();
    let targets = wanted.len();
    let asked: u64 = wanted.iter().map(Wanted::size).sum();
    let planned = wanted.into_iter().map_while(|one| fit(ctx, &mut state, one, true)).count();
    let hold: u64 = state.blocks.iter().map(|block| block.size).sum();
    drop(state);
    drop(gone);
    let held = held();
    tracing::info!(targets, planned, asked_mb = asked >> 20, hold_mb = hold >> 20, occupied_mb = held.occupied >> 20, unclaimed_mb = held.unclaimed >> 20, block_occupied_mb = ?block_occupied_mb(), "render targets: laid over each other where the title does");
}

/// The occupied union of each block, in MiB, for the plan log.
fn block_occupied_mb() -> Vec<u64> {
    state().blocks.iter().map(|block| {
        let mut spans: Vec<(u64, u64)> = block.placed.iter().filter(|p| !p.waits).map(|p| (p.from, p.to)).collect();
        spans.sort_unstable();
        let mut occupied = 0u64;
        let mut end = 0u64;
        for (from, to) in spans {
            occupied += to.saturating_sub(end.max(from));
            end = end.max(to);
        }
        (occupied + (1 << 19)) >> 20
    }).collect()
}

pub(super) fn place(ctx: &'static VkContext, one: Wanted) -> Option<Share> {
    let mut state = state();
    let size = one.size();
    let waits = state.blocks.iter_mut().find_map(|block| {
        let memory = block.memory;
        let placed = block.placed.iter_mut().find(|p| p.waits && p.va == one.va && p.to - p.from == size && p.member.under == one.member.under)?;
        (one.needs.memoryTypeBits >> block.kind & 1 != 0).then(|| {
            placed.waits = false;
            placed.id = NEXT.fetch_add(1, Ordering::Relaxed);
            (memory, placed.from, placed.id)
        })
    });
    let found = waits.or_else(|| fit(ctx, &mut state, one, false));
    drop(state);
    found.map(|(memory, offset, id)| Share { memory, offset, id })
}

/// Among the blocks a target fits in, the one leaving the least tail waste; ties go to the
/// earliest block.
fn best_fit(size: u64, choices: impl Iterator<Item = (usize, u64, u64)>) -> Option<(usize, u64)> {
    choices
        .map(|(index, block_size, at)| (block_size.saturating_sub(at.saturating_add(size)), index, at))
        .min()
        .map(|(_, index, at)| (index, at))
}

fn fit(ctx: &'static VkContext, state: &mut State, one: Wanted, waits: bool) -> Option<(VkDeviceMemory, u64, u64)> {
    let kind = ctx.find_memory_type(one.needs.memoryTypeBits, VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT, 0)?;
    let (size, align) = (one.size(), one.needs.alignment.max(PAGE));
    let blocks = &mut state.blocks;
    let found = best_fit(size, blocks.iter().enumerate().filter(|(_, block)| block.kind == kind && block.size >= size).filter_map(|(index, block)| {
        lowest(size, align, block.size, &block.placed, |p| one.member.may_overlap(size, &p.member, p.to - p.from)).map(|at| (index, block.size, at))
    }));
    let (index, offset) = match found {
        Some(found) => found,
        None => {
            let bytes = BLOCK.max(size);
            let memory = allocate(ctx, bytes, kind)?;
            blocks.push(Block { ctx, memory, kind, size: bytes, placed: Vec::new(), idle: false });
            (blocks.len() - 1, 0)
        }
    };
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let member = Arc::new(one.member);
    blocks[index].placed.push(Placed { va: one.va, id, from: offset, to: offset + size, member, planned: state.plan, waits });
    Some((blocks[index].memory, offset, id))
}

fn allocate(ctx: &'static VkContext, bytes: u64, kind: u32) -> Option<VkDeviceMemory> {
    let compressed = VkMemoryCompressedImagesPENGVIN {
        s_type: VK_STRUCTURE_TYPE_MEMORY_COMPRESSED_IMAGES_PENGVIN,
        next: std::ptr::null(),
    };
    let compresses = SHARE_COMPRESSED.on() && ctx.host().compresses_alone();
    let info = VkMemoryAllocateInfo {
        sType: VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO,
        pNext: if compresses { (&raw const compressed).cast() } else { std::ptr::null() },
        allocationSize: bytes,
        memoryTypeIndex: kind,
    };
    let heap = ctx.memory_properties.memoryTypes[kind as usize].heapIndex;
    let fits = || ctx.measured_heap(heap).is_none_or(|room| room.free >= bytes);
    if !fits() {
        crate::console_side::trim_heap(heap, true);
        super::memory::reclaim_card_spares();
        if !fits() {
            static TOLD: std::sync::Once = std::sync::Once::new();
            TOLD.call_once(|| tracing::warn!(mb = bytes >> 20, "render targets: no card memory to share, each takes its own"));
            return None;
        }
    }
    let mut memory = VK_NULL_HANDLE;
    crate::footprint::site(crate::footprint::Site::ImageBlock);
    let made = unsafe { (ctx.dev.allocate_memory)(ctx.device, &info, std::ptr::null(), &mut memory) };
    (made == VK_SUCCESS).then_some(memory)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn placed(from: u64, to: u64) -> Placed {
        Placed {
            va: 0,
            id: 0,
            from,
            to,
            member: Arc::new(Member::new(Vec::new(), to - from, 0)),
            planned: 0,
            waits: false,
        }
    }

    #[test]
    fn backing_blocks_are_a_64_mib_granularity() {
        assert_eq!(BLOCK, 64 << 20);
        // The 1440p occupied union (687.81 MiB) needs eleven 64 MiB blocks, not six 128 MiB ones.
        assert_eq!(688u64.div_ceil(BLOCK >> 20) * (BLOCK >> 20), 704);
    }

    #[test]
    fn best_fit_picks_the_least_tail_waste() {
        let mib = 1 << 20;
        // Block 0 leaves 60 MiB of tail, block 1 leaves 4 MiB: block 1 wins though it is later.
        assert_eq!(best_fit(16 * mib, [(0, 128 * mib, 52 * mib), (1, 64 * mib, 44 * mib)].into_iter()), Some((1, 44 * mib)));
        // An exact fit beats everything, and ties go to the earliest block.
        assert_eq!(best_fit(16 * mib, [(0, 64 * mib, 0), (1, 64 * mib, 48 * mib)].into_iter()), Some((1, 48 * mib)));
        assert_eq!(best_fit(16 * mib, [(2, 64 * mib, 8 * mib), (0, 64 * mib, 8 * mib)].into_iter()), Some((0, 8 * mib)));
        assert_eq!(best_fit(16 * mib, std::iter::empty()), None);
    }

    #[test]
    fn lowest_packs_after_a_span_that_cannot_overlap() {
        let mib = 1 << 20;
        let room = 64 * mib;
        let placed = [placed(0, 32 * mib)];
        assert_eq!(lowest(16 * mib, PAGE, room, &placed, |_| 0), Some(32 * mib));
        // Fully overlapping the span leaves the start free.
        assert_eq!(lowest(16 * mib, PAGE, room, &placed, |_| 32 * mib), Some(0));
        // A request that does not fit the room has no place.
        assert_eq!(lowest(48 * mib, PAGE, room, &placed, |_| 0), None);
    }
}
