use super::super::harness::{Runner, SAMPLED};
use super::super::image::NativeImageDesc;
use super::super::retile::cmd_transition_image;
use super::*;

const W: u32 = 128;
const H: u32 = 72;
const HUD_W: u32 = W * 3 / 2;
const HUD_H: u32 = H * 3 / 2;

fn upload(
    ctx: &'static VkContext,
    runner: &Runner,
    desc: NativeImageDesc,
    data: &[u8],
) -> NativeImage {
    let image = runner.texture(desc, data).unwrap();
    ctx.submit_one_shot(ctx.graphics_queue(), |cmd| {
        cmd_transition_image(
            ctx,
            cmd,
            image.image,
            VK_IMAGE_ASPECT_COLOR_BIT,
            SAMPLED,
            VK_IMAGE_LAYOUT_GENERAL,
            VK_PIPELINE_STAGE_2_ALL_GRAPHICS_BIT,
            VK_ACCESS_2_SHADER_SAMPLED_READ_BIT,
            VK_PIPELINE_STAGE_2_FRAGMENT_SHADER_BIT,
            VK_ACCESS_2_SHADER_SAMPLED_READ_BIT,
        );
        Ok(())
    })
    .unwrap();
    image
}

const READ: VkImageLayout = VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL;

fn render(
    runner: &Runner,
    composer: &Composer,
    planes: &[Plane],
    mode: Composition,
    dxgi: u32,
) -> Vec<u8> {
    runner.canvas(&[dxgi], None, W, H).unwrap().capture(|cmd, image, view, extent| {
        composer.record_into(cmd, planes, image, view, extent, READ, mode, None, Overlays::default());
    })
}

fn pixel(bytes: &[u8], x: u32, y: u32) -> [u8; 4] {
    let at = ((y * W + x) * 4) as usize;
    bytes[at..at + 4].try_into().unwrap()
}

fn hud() -> Vec<u8> {
    (0..HUD_H)
        .flat_map(|y| {
            (0..HUD_W).flat_map(move |x| {
                if (HUD_W / 2..HUD_W * 7 / 8).contains(&x)
                    && (HUD_H / 4..HUD_H * 3 / 4).contains(&y)
                {
                    if x == HUD_W / 2 {
                        [48, 16, 0, 64]
                    } else if (HUD_W * 3 / 4..HUD_W * 3 / 4 + 3).contains(&x) {
                        [255, 255, 255, 255]
                    } else {
                        [96, 32, 0, 128]
                    }
                } else {
                    [0, 0, 0, 0]
                }
            })
        })
        .collect()
}

#[test]
fn present_direct_keeps_native_sdr_pixels_with_a_visible_hud() {
    let ctx = VkContext::global().unwrap();
    let runner = Runner::new(ctx).unwrap();
    let composer = Composer::new(ctx, VK_FORMAT_B8G8R8A8_UNORM, Output::Sdr).unwrap();
    let scene_bytes: Vec<_> = (0..H)
        .flat_map(|_| {
            (0..W).flat_map(|x| {
                if x < W / 2 && x % 2 == 0 {
                    [224, 176, 120, 255]
                } else {
                    [40, 80, 120, 255]
                }
            })
        })
        .collect();
    let scene = upload(
        ctx,
        &runner,
        NativeImageDesc::tex2d(28, W, H, 1),
        &scene_bytes,
    );
    let hud = upload(
        ctx,
        &runner,
        NativeImageDesc::tex2d(28, HUD_W, HUD_H, 1),
        &hud(),
    );
    for placement in [None, Some([0.25 + 0.5 / W as f32, 0.125, 0.95, 0.875])] {
        let planes = [
            Plane::new(&scene, Space::Srgb),
            Plane { placement, ..Plane::new(&hud, Space::Srgb) },
        ];
        let before = render(&runner, &composer, &planes, Composition::Legacy, 87);
        let after = render(&runner, &composer, &planes, Composition::PreserveNativeSdr, 87);
        let mut mislabeled = planes;
        mislabeled[1].space = Space::Pq;
        assert_eq!(
            render(&runner, &composer, &mislabeled, Composition::Legacy, 87),
            render(&runner, &composer,
                &mislabeled,
                Composition::PreserveNativeSdr,
                87
            ),
            "even an RGBA8 source of a PQ plane must stay on the grid"
        );
        let mut changed = 0;
        for y in 0..H {
            for x in 0..W / 4 {
                let [r, g, b, a] = pixel(&scene_bytes, x, y);
                assert_eq!(pixel(&after, x, y), [b, g, r, a], "uncovered scene {x},{y}");
                changed += usize::from(pixel(&before, x, y) != [b, g, r, a]);
            }
        }
        assert!(
            changed > 0,
            "the legacy grid must exercise the scene resampling"
        );
        let got = pixel(&after, W * 5 / 8 + 3, H / 2);
        let want = [60u8, 72, 116, 255];
        assert!(
            got.into_iter().zip(want).all(|(a, b)| a.abs_diff(b) <= 1),
            "HUD blend: {got:?}"
        );
    }
}

/// The primaries and white of an output that is neither BT.709 nor of its white.
const OUTPUT: [[f64; 2]; 4] = [[0.681580, 0.312805], [0.276260, 0.640518], [0.140488, 0.054932], [0.312423, 0.329444]];

/// Every pixel another colour, covering each channel's range.
fn colours() -> Vec<u8> {
    (0..H).flat_map(|y| (0..W).flat_map(move |x| [(x * 2) as u8, (y * 255 / (H - 1)) as u8, (x * 37 + y * 91) as u8, 255])).collect()
}

fn converted_near(got: &[u8], plain: &[u8], conversion: &Conversion, by: u8, what: &str) {
    for (at, (got, plain)) in got.as_chunks::<4>().0.iter().zip(plain.as_chunks::<4>().0.iter()).enumerate() {
        let [r, g, b] = conversion.bytes([plain[2], plain[1], plain[0]]);
        let apart = [b, g, r].iter().zip(got).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
        assert!(apart <= by, "{what}: pixel {at} is {got:?}, from {plain:?} the CPU makes {:?}", [b, g, r]);
        assert_eq!(got[3], plain[3], "{what}: alpha of pixel {at}");
    }
}

#[test]
fn the_picture_is_converted_once_on_every_path() {
    let ctx = VkContext::global().unwrap();
    let runner = Runner::new(ctx).unwrap();
    let conversion = Conversion::between(&OUTPUT).unwrap();
    let format = VK_FORMAT_B8G8R8A8_UNORM;
    let plain = Composer::new(ctx, format, Output::Sdr).unwrap();
    let converting = Composer::converting(ctx, format, Output::Sdr, Some(conversion)).unwrap();
    let scene = upload(ctx, &runner, NativeImageDesc::tex2d(28, W, H, 1), &colours());
    // Opaque, clear and white texels alone: a translucent colour is converted before the blend, not after.
    let opaque: Vec<u8> = hud()
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|p| if p[3] == 0 || p[3] == 255 { [p[0], p[1], p[2], p[3]] } else { [210, 60, 20, 255] })
        .collect();
    let ui = upload(ctx, &runner, NativeImageDesc::tex2d(28, HUD_W, HUD_H, 1), &opaque);
    let small = upload(ctx, &runner, NativeImageDesc::tex2d(28, W, H, 1), &{
        let mut one = vec![0; (W * H * 4) as usize];
        one[..(W * H * 2) as usize].as_chunks_mut::<4>().0.iter_mut().for_each(|p| *p = [210, 60, 20, 255]);
        one
    });

    let alone = [Plane::new(&scene, Space::Srgb)];
    let two = [Plane::new(&scene, Space::Srgb), Plane::new(&small, Space::Srgb)];
    for (planes, mode, what) in [
        (&alone[..], (|| Composition::PreserveNativeSdr) as fn() -> Composition, "the scene alone"),
        (&two[..], || Composition::PreserveNativeSdr, "two planes on the target"),
    ] {
        let before = render(&runner, &plain, planes, mode(), 87);
        converted_near(&render(&runner, &converting, planes, mode(), 87), &before, &conversion, 1, what);
    }

    // The grid holds ten bits and the plain picture eight: one code more.
    let shrunk = [Plane::new(&scene, Space::Srgb), Plane::new(&ui, Space::Srgb)];
    let before = render(&runner, &plain, &shrunk, Composition::Legacy, 87);
    let after = render(&runner, &converting, &shrunk, Composition::Legacy, 87);
    let steep = |p: &[u8; 4]| p[..3].iter().any(|&v| v < 24);
    for (after, before) in after.as_chunks::<4>().0.iter().zip(before.as_chunks::<4>().0.iter()).filter(|(_, before)| !steep(before)) {
        converted_near(after, before, &conversion, 2, "the grid");
    }

    // As with frame generation: the scene first, the interface over it afterwards.
    let layered = |composer: &Composer| {
        runner.canvas(&[87], None, W, H).unwrap().capture(|cmd, image, view, extent| {
            let over = composer.split(&two, extent, true).unwrap();
            composer.record_scene(cmd, &two, image, view, extent, VK_IMAGE_LAYOUT_PRESENT_SRC_KHR);
            composer.record_over_scene(cmd, (image, view), extent, &over, Overlays::default());
            let shown = (VK_IMAGE_LAYOUT_PRESENT_SRC_KHR, VK_PIPELINE_STAGE_2_ALL_COMMANDS_BIT, VK_ACCESS_2_MEMORY_WRITE_BIT);
            let read = (READ, VK_PIPELINE_STAGE_2_ALL_COMMANDS_BIT, VK_ACCESS_2_MEMORY_READ_BIT);
            composer.barrier(cmd, None, &[transition(image, shown, read)]);
        })
    };
    converted_near(&layered(&converting), &layered(&plain), &conversion, 1, "scene and layer");
}

#[test]
fn a_conversion_to_bt709_changes_nothing() {
    let ctx = VkContext::global().unwrap();
    let runner = Runner::new(ctx).unwrap();
    let same = Conversion::between(&[[0.64, 0.33], [0.30, 0.60], [0.15, 0.06], [0.3127, 0.3290]]);
    let scene = upload(ctx, &runner, NativeImageDesc::tex2d(28, W, H, 1), &colours());
    let planes = [Plane::new(&scene, Space::Srgb)];
    let [plain, converted] = [None, same].map(|conversion| {
        let composer = Composer::converting(ctx, VK_FORMAT_B8G8R8A8_UNORM, Output::Sdr, conversion).unwrap();
        render(&runner, &composer, &planes, Composition::PreserveNativeSdr, 87)
    });
    let source: Vec<u8> = colours().as_chunks::<4>().0.iter().flat_map(|p| [p[2], p[1], p[0], p[3]]).collect();
    assert_eq!(plain, source, "not converted: the title's own bytes");
    assert_eq!(converted, source);
}
