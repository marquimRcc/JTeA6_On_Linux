//! `display.output_colour`: the SDR picture converted to the colour of the output its window is on, with the window's
//! surface declared as being in that colour. The compositor then has nothing to convert, which lets KWin scan the
//! window out directly on an output with an ICC profile.
//!
//! The conversion is the one KWin (6.8, `ColorDescription::toOther`) makes of a window that declares nothing: such a
//! window is BT.709 with a pure 2.2 gamma, and a perceptual conversion goes through linear light, adapts the white
//! point with Bradford's matrix and maps black to black and reference white to reference white. The output's side is
//! gamma 2.2 too, or [`Conversion::for_output`] refuses it.
//!
//! The two halves stand or fall together: the swapchain is made with `VK_COLOR_SPACE_PASS_THROUGH_EXT` exactly when
//! its composer converts, and only then is the surface declared (`SwapchainPresenter::recreate_swapchain`). AMD's frame
//! generation swapchain and neural rendering are not made for such a swapchain: with either, the picture is left as it
//! was ([`Asked::taken`]).

use std::time::{Duration, Instant};

use pengvin_win32::wayland::{Description, GAMMA22, OutputColour};
use pengvin_win32::window::NativeWindow;

use super::compose::Output;
use super::ffi::*;

type Matrix = [[f64; 3]; 3];

/// CIE 1931 xy of red, green, blue and white.
const BT709: [[f64; 2]; 4] = [[0.64, 0.33], [0.30, 0.60], [0.15, 0.06], [0.3127, 0.3290]];
const BRADFORD: Matrix = [[0.8951, 0.2664, -0.1614], [-0.7502, 1.7135, 0.0367], [0.0389, -0.0685, 1.0296]];
const GAMMA: f32 = 2.2;
/// How long an output has to have no news before it is asked again. The picture stays right meanwhile, as the compositor
/// converts from the description declared before. Night light changes it in many small steps.
const SETTLE: Duration = Duration::from_secs(3);
/// How often a frame looks for news. The others only read the clock: what the compositor sends waits in its queue.
const LOOK: Duration = Duration::from_millis(500);
/// The least time from a swapchain made for the output's news to the next question, for news that keeps coming a little
/// more than `SETTLE` apart.
const REMAKE: Duration = Duration::from_secs(60);
/// How often an output that failed to describe itself is asked again without news, each time after twice the wait.
const RETRIES: u32 = 5;

fn times(a: &Matrix, b: &Matrix) -> Matrix {
    std::array::from_fn(|r| std::array::from_fn(|c| (0..3).map(|k| a[r][k] * b[k][c]).sum()))
}

fn apply(m: &Matrix, v: [f64; 3]) -> [f64; 3] {
    m.map(|row| (0..3).map(|k| row[k] * v[k]).sum())
}

/// None for a matrix too close to a singular one.
fn inverse(m: &Matrix) -> Option<Matrix> {
    let minor = |r: usize, c: usize| {
        let (r1, r2, c1, c2) = ((r + 1) % 3, (r + 2) % 3, (c + 1) % 3, (c + 2) % 3);
        m[r1][c1] * m[r2][c2] - m[r1][c2] * m[r2][c1]
    };
    let det: f64 = (0..3).map(|c| m[0][c] * minor(0, c)).sum();
    (det.is_finite() && det.abs() > 1e-6).then(|| std::array::from_fn(|r| std::array::from_fn(|c| minor(c, r) / det)))
}

fn xyz([x, y]: [f64; 2]) -> [f64; 3] {
    [x / y, 1.0, (1.0 - x - y) / y]
}

/// Linear RGB of these primaries to XYZ, white at Y = 1. None for primaries that span no gamut around their white.
fn to_xyz(primaries: &[[f64; 2]; 4]) -> Option<Matrix> {
    if primaries.iter().flatten().any(|v| !(0.0..=1.0).contains(v)) || primaries.iter().any(|p| p[1] < 1e-3) {
        return None;
    }
    let [red, green, blue, white] = primaries.map(xyz);
    let columns: Matrix = std::array::from_fn(|r| [red[r], green[r], blue[r]]);
    let scale = apply(&inverse(&columns)?, white);
    scale.iter().all(|&s| s.is_finite() && s > 1e-3).then(|| columns.map(|row| std::array::from_fn(|c| row[c] * scale[c])))
}

/// BT.709 light to light of an output's primaries, both relative to their white.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Conversion([[f32; 3]; 3]);

impl Conversion {
    pub(crate) fn between(output: &[[f64; 2]; 4]) -> Option<Self> {
        let from = to_xyz(&BT709)?;
        let to = inverse(&to_xyz(output)?)?;
        let cones = |white| apply(&BRADFORD, xyz(white));
        let (source, target) = (cones(BT709[3]), cones(output[3]));
        let scaled: Matrix = std::array::from_fn(|r| BRADFORD[r].map(|v| v * target[r] / source[r]));
        let adapted = times(&inverse(&BRADFORD)?, &scaled);
        let matrix = times(&to, &times(&adapted, &from));
        matrix.iter().flatten().all(|v| v.is_finite()).then(|| Self(matrix.map(|row| row.map(|v| v as f32))))
    }

    /// The conversion to an output that says this of itself, or why there is none to make.
    pub(crate) fn for_output(described: &Description) -> Result<Self, String> {
        match described.luminance.transfer {
            Some(GAMMA22) => {}
            Some(other) => return Err(format!("the output's transfer function is {other}, not gamma 2.2")),
            None => return Err("the output names no transfer function".into()),
        }
        // Its white must be the brightest code: on an HDR output, or one dimmed in software, it is not.
        let (max, reference) = (described.luminance.max, described.luminance.reference);
        if max.is_none() || max != reference {
            return Err(format!("the output's white is not its brightest code (white {reference:?}, brightest {max:?} nits)"));
        }
        let primaries = described.primaries.as_ref().ok_or("the output gives no primaries")?;
        Self::between(primaries).ok_or_else(|| format!("the output's primaries are not valid: {primaries:?}"))
    }

    /// The conversion on the CPU of a gamma 2.2 encoded colour: the reference the shaders are checked against, and what
    /// the panels copied onto the picture use.
    pub fn apply(&self, encoded: [f32; 3]) -> [f32; 3] {
        let light = encoded.map(|v| v.max(0.0).powf(GAMMA));
        self.0.map(|row| (0..3).map(|k| row[k] * light[k]).sum::<f32>().clamp(0.0, 1.0).powf(1.0 / GAMMA))
    }

    /// [`Self::apply`] on 8-bit values.
    pub(crate) fn bytes(&self, colour: [u8; 3]) -> [u8; 3] {
        self.apply(colour.map(|v| f32::from(v) / 255.0)).map(|v| (v * 255.0).round() as u8)
    }

    /// The matrix's bits, row by row, as `plane.frag` takes them.
    pub(crate) fn constants(&self) -> [u32; 9] {
        std::array::from_fn(|k| self.0[k / 3][k % 3].to_bits())
    }
}

/// What the presenter knows before it asks the compositor.
#[derive(Clone, Copy)]
pub(crate) struct Asked<'a> {
    pub output: Output,
    pub wayland: bool,
    pub gamescope: bool,
    pub formats: &'a [VkSurfaceFormatKHR],
    /// What works on the swapchain's images and does not take a converted picture.
    pub taken: Option<&'static str>,
}

impl Asked<'_> {
    /// The surface format of a converted picture, on a window that can be declared.
    fn format(self) -> Result<VkSurfaceFormatKHR, &'static str> {
        if self.output != Output::Sdr {
            return Err("the picture is HDR10");
        }
        if self.gamescope {
            return Err("the window is under gamescope");
        }
        if !self.wayland {
            return Err("the window is not a Wayland one");
        }
        // Mesa makes no colour surface of its own for this one, whatever the compositor supports: two for the same
        // wl_surface are a protocol error.
        [VK_FORMAT_B8G8R8A8_UNORM, VK_FORMAT_R8G8B8A8_UNORM]
            .into_iter()
            .map(|format| VkSurfaceFormatKHR { format, colorSpace: VK_COLOR_SPACE_PASS_THROUGH_EXT })
            .find(|f| self.formats.contains(f))
            .ok_or("the driver offers no 8-bit pass-through surface format")
    }

    /// The surface format of a converted picture. `describe` is asked only once nothing else refuses.
    pub(crate) fn decide(
        self,
        describe: impl FnOnce() -> Result<(Description, String), String>,
    ) -> Result<(VkSurfaceFormatKHR, Conversion, Description, String), String> {
        let format = self.format()?;
        if let Some(taken) = self.taken {
            return Err(taken.into());
        }
        let (described, named) = describe()?;
        let conversion = Conversion::for_output(&described)?;
        Ok((format, conversion, described, named))
    }
}

/// When the output is asked again.
#[derive(Clone, Copy, Default)]
struct Watch {
    looked: Option<Instant>,
    /// The last news not asked about yet.
    news: Option<Instant>,
    /// When it last failed to describe itself, and how many times in a row.
    failed: Option<(Instant, u32)>,
    remade: Option<Instant>,
}

impl Watch {
    /// Whether this frame looks for news.
    fn look(&mut self, now: Instant) -> bool {
        let looks = self.looked.is_none_or(|at| now.saturating_duration_since(at) >= LOOK);
        if looks {
            self.looked = Some(now);
        }
        looks
    }

    fn news(&mut self, now: Instant) {
        self.news = Some(now);
        self.failed = None;
    }

    /// The output was asked, and did or did not describe itself.
    fn told(&mut self, now: Instant, described: bool) {
        self.news = None;
        self.failed = (!described).then(|| (now, self.failed.map_or(1, |(_, times)| times + 1)));
    }

    fn due(&self, now: Instant) -> bool {
        let past = |at: Instant, wait| now.saturating_duration_since(at) >= wait;
        if self.remade.is_some_and(|at| !past(at, REMAKE)) {
            return false;
        }
        match (self.news, self.failed) {
            (Some(at), _) => past(at, SETTLE),
            (None, Some((at, times))) => times <= RETRIES && past(at, SETTLE * (1 << (times - 1))),
            (None, None) => false,
        }
    }
}

/// What an output asked again calls for.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    Keep,
    /// The same conversion under another description: the surface alone is declared again.
    Declare,
    Remake,
}

/// `used`: what the swapchain's picture is converted with and declared as, None for one left as it is. `told`: None for
/// an output that failed to say, which leaves a picture declared before as right as it was.
fn step(used: Option<&(Conversion, Description)>, told: Option<&Description>) -> Step {
    let Some(told) = told else { return Step::Keep };
    match (used, Conversion::for_output(told)) {
        (None, Err(_)) => Step::Keep,
        (Some((conversion, described)), Ok(now)) if *conversion == now => {
            if described == told { Step::Keep } else { Step::Declare }
        }
        _ => Step::Remake,
    }
}

/// The presenter's side of `display.output_colour`; made only when it is on.
pub(crate) struct Declared {
    source: Result<OutputColour, String>,
    /// The last decision was the output's to make, so news of it may change it.
    described: bool,
    watch: Watch,
    used: Option<(Conversion, Description)>,
    /// `Asked::taken` of the last decision, None where nothing it says would change it.
    taken: Option<Option<&'static str>>,
    /// What `declare` says in the log.
    news: String,
    logged: String,
}

impl Declared {
    pub(crate) fn asked(window: NativeWindow) -> Option<Self> {
        crate::settings::settings().output_colour.then(|| Self {
            source: pengvin_win32::window::output_colour(window),
            described: false,
            watch: Watch::default(),
            used: None,
            taken: None,
            news: String::new(),
            logged: String::new(),
        })
    }

    /// What the next swapchain is made with: the format and conversion of a declared picture, or None for the picture
    /// as it always was. Says so in the log when that is news.
    pub(crate) fn decide(&mut self, asked: Asked<'_>) -> Option<(VkSurfaceFormatKHR, Conversion)> {
        self.described = false;
        self.taken = (self.source.is_ok() && asked.format().is_ok()).then_some(asked.taken);
        let (source, described, watch) = (&mut self.source, &mut self.described, &mut self.watch);
        let decided = asked.decide(|| {
            let source = source.as_mut().map_err(|why| why.clone())?;
            *described = true;
            let now = Instant::now();
            if source.news() {
                watch.news(now);
            }
            let told = source.describe();
            // A failure told before is not another one.
            if told.is_ok() || watch.failed.is_none() {
                watch.told(now, told.is_ok());
            }
            told
        });
        match decided {
            Ok((format, conversion, described, named)) => {
                self.uses(conversion, described, &named);
                Some((format, conversion))
            }
            Err(why) => {
                self.used = None;
                if self.logged != why {
                    tracing::info!(%why, "output colour: not declared, the picture is not converted");
                    self.logged = why;
                }
                None
            }
        }
    }

    fn uses(&mut self, conversion: Conversion, described: Description, named: &str) {
        self.used = Some((conversion, described));
        self.news = format!(
            "{named}, primaries (red, green, blue, white) {:?}, matrix {:?}",
            described.primaries.unwrap_or_default(), conversion.0,
        );
    }

    /// Whether what else works on the swapchain's images is no longer what the last decision went by.
    pub(crate) fn retaken(&self, taken: Option<&'static str>) -> bool {
        self.taken.is_some_and(|decided| decided != taken)
    }

    /// Whether the output is to be asked again ([`Self::remakes`]): it had news and then none for a while, or it failed
    /// to describe itself. For every frame: most only read the clock.
    pub(crate) fn due(&mut self) -> bool {
        let Ok(source) = &mut self.source else { return false };
        if !self.described {
            return false;
        }
        let now = Instant::now();
        if !self.watch.look(now) {
            return false;
        }
        if source.news() {
            self.watch.news(now);
        }
        self.watch.due(now)
    }

    /// Asks the output again, waiting for the compositor; true when the swapchain has to be made again for what it says.
    /// With the same conversion the surface is only declared again, which holds from its next commit on, whichever
    /// thread presents it: the pictures before and after are converted alike.
    pub(crate) fn remakes(&mut self) -> bool {
        let Ok(source) = &mut self.source else { return false };
        let told = source.describe_again();
        let now = Instant::now();
        self.watch.told(now, told.is_ok());
        match (step(self.used.as_ref(), told.as_ref().ok().map(|(described, _)| described)), self.used, told) {
            (Step::Declare, Some((conversion, _)), Ok((described, named))) => {
                self.uses(conversion, described, &named);
                self.declare().is_err()
            }
            (Step::Remake, ..) => {
                self.watch.remade = Some(now);
                true
            }
            _ => false,
        }
    }

    /// Declares the surface as last decided. One that cannot be is not asked for again.
    pub(crate) fn declare(&mut self) -> Result<(), String> {
        let declared = self.source.as_mut().map_err(|why| why.clone()).and_then(OutputColour::declare);
        match &declared {
            Ok(()) if self.logged != self.news => {
                tracing::info!(output = %self.news, "output colour: declared, and the picture converted to it");
                self.logged.clone_from(&self.news);
            }
            Ok(()) => {}
            Err(why) => self.source = Err(why.clone()),
        }
        declared
    }

    pub(crate) fn withdraw(&mut self) {
        if let Ok(source) = &mut self.source {
            source.withdraw();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pengvin_win32::wayland::Luminance;

    /// What KWin told of the display this was made for.
    const DISPLAY: [[f64; 2]; 4] = [[0.681580, 0.312805], [0.276260, 0.640518], [0.140488, 0.054932], [0.312423, 0.329444]];

    fn described(primaries: [[f64; 2]; 4]) -> Description {
        let luminance =
            Luminance { max: Some(139.0), reference: Some(139.0), transfer: Some(GAMMA22), ..Luminance::default() };
        Description { luminance, primaries: Some(primaries), target_primaries: None }
    }

    fn near(a: &[[f32; 3]; 3], b: &[[f32; 3]; 3], by: f32) {
        assert!(a.iter().flatten().zip(b.iter().flatten()).all(|(a, b)| (a - b).abs() <= by), "{a:?} against {b:?}");
    }

    #[test]
    fn bt709_to_itself_is_the_identity() {
        let same = Conversion::for_output(&described(BT709)).unwrap();
        near(&same.0, &[[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]], 1e-6);
        for v in 0..=255u8 {
            assert_eq!(same.bytes([v, 255 - v, v / 2]), [v, 255 - v, v / 2]);
        }
    }

    #[test]
    fn white_and_greys_stay() {
        let adobe = [[0.64, 0.33], [0.21, 0.71], [0.15, 0.06], [0.3127, 0.3290]];
        let dci = [[0.680, 0.320], [0.265, 0.690], [0.150, 0.060], [0.314, 0.351]];
        for primaries in [DISPLAY, adobe, dci] {
            let conversion = Conversion::between(&primaries).unwrap();
            for row in conversion.0 {
                assert!((row.iter().sum::<f32>() - 1.0).abs() < 1e-6, "{row:?}");
            }
            for v in 0..=255 {
                assert_eq!(conversion.bytes([v; 3]), [v; 3]);
            }
        }
    }

    /// Expected values from a separate calculation in exact fractions, by Gaussian elimination.
    #[test]
    fn matches_an_independent_calculation() {
        let p3 = [[0.68, 0.32], [0.265, 0.69], [0.15, 0.06], [0.3127, 0.3290]];
        let display = Conversion::for_output(&described(DISPLAY)).unwrap();
        near(
            &display.0,
            &[
                [0.852_587_03, 0.117_015_95, 0.030_397_02],
                [0.040_908_26, 0.957_913_3, 0.001_178_47],
                [0.012_335_15, 0.029_481_94, 0.958_182_92],
            ],
            1e-6,
        );
        near(
            &Conversion::between(&p3).unwrap().0,
            &[
                [0.822_461_97, 0.177_538_03, 0.0],
                [0.033_194_2, 0.966_805_8, 0.0],
                [0.017_082_63, 0.072_397_44, 0.910_519_93],
            ],
            1e-6,
        );
        for (from, to) in [
            ([255, 0, 0], [237, 60, 35]),
            ([0, 255, 0], [96, 250, 51]),
            ([0, 0, 255], [52, 12, 250]),
            ([200, 120, 40], [190, 124, 51]),
            ([30, 90, 160], [52, 89, 158]),
        ] {
            assert_eq!(display.bytes(from), to, "{from:?}");
        }
    }

    #[test]
    fn an_output_that_cannot_be_matched_is_refused() {
        let good = described(DISPLAY);
        let with = |edit: fn(&mut Description)| {
            let mut described = good;
            edit(&mut described);
            Conversion::for_output(&described).unwrap_err()
        };
        assert!(with(|d| d.luminance.transfer = Some(11)).contains("not gamma 2.2"));
        assert!(with(|d| d.luminance.transfer = None).contains("no transfer function"));
        assert!(with(|d| d.luminance.reference = Some(80.0)).contains("brightest"));
        assert!(with(|d| (d.luminance.max, d.luminance.reference) = (None, None)).contains("brightest"));
        assert!(with(|d| d.primaries = None).contains("no primaries"));
        // On one line, no height, white outside of the gamut, not a number.
        assert!(with(|d| d.primaries = Some([[0.3, 0.3], [0.4, 0.4], [0.5, 0.5], [0.31, 0.33]])).contains("not valid"));
        assert!(with(|d| d.primaries = Some([[0.0; 2]; 4])).contains("not valid"));
        assert!(with(|d| d.primaries.as_mut().unwrap()[3] = [0.7, 0.2]).contains("not valid"));
        assert!(with(|d| d.primaries.as_mut().unwrap()[0][0] = f64::NAN).contains("not valid"));
    }

    #[test]
    fn a_presenter_that_cannot_declare_does_not_convert() {
        let pass = |format| VkSurfaceFormatKHR { format, colorSpace: VK_COLOR_SPACE_PASS_THROUGH_EXT };
        let srgb = VkSurfaceFormatKHR { format: VK_FORMAT_B8G8R8A8_UNORM, colorSpace: VK_COLOR_SPACE_SRGB_NONLINEAR_KHR };
        let formats = [srgb, pass(VK_FORMAT_R8G8B8A8_UNORM), pass(VK_FORMAT_B8G8R8A8_UNORM)];
        let good = Asked { output: Output::Sdr, wayland: true, gamescope: false, formats: &formats, taken: None };
        let told = || Ok((described(DISPLAY), "a display".to_string()));

        let (format, conversion, ..) = good.decide(told).unwrap();
        assert!(format == formats[2]);
        assert_eq!(Some(conversion), Conversion::between(&DISPLAY));

        let unasked = || -> Result<(Description, String), String> { panic!("asked the compositor") };
        for (asked, why) in [
            (Asked { output: Output::Hdr10, ..good }, "HDR10"),
            (Asked { wayland: false, ..good }, "not a Wayland"),
            (Asked { gamescope: true, ..good }, "gamescope"),
            (Asked { formats: &formats[..1], ..good }, "pass-through"),
            (Asked { taken: Some("something else presents"), ..good }, "something else presents"),
        ] {
            assert!(asked.decide(unasked).err().unwrap().contains(why));
        }
        let missing = good.decide(|| Err("the compositor offers no wp_color_manager_v1".into()));
        assert!(missing.err().unwrap().contains("wp_color_manager_v1"));
    }

    /// Runs `watch` from `from` on for `seconds`, a frame each 10 ms: when it was due, each answered at once with
    /// `answer` as `Declared::remakes` would.
    fn run(watch: &mut Watch, from: Instant, seconds: u64, news: impl Fn(u64) -> bool, answer: Step, ok: bool) -> Vec<u64> {
        let (mut due, mut waiting) = (Vec::new(), false);
        for ms in (0..seconds * 1000).step_by(10) {
            let now = from + Duration::from_millis(ms);
            waiting |= news(ms);
            if !watch.look(now) {
                continue;
            }
            if std::mem::take(&mut waiting) {
                watch.news(now);
            }
            if watch.due(now) {
                due.push(ms);
                watch.told(now, ok);
                if answer == Step::Remake {
                    watch.remade = Some(now);
                }
            }
        }
        due
    }

    #[test]
    fn an_output_is_asked_again_once_its_news_settles() {
        let from = Instant::now();
        assert_eq!(run(&mut Watch::default(), from, 600, |_| false, Step::Keep, true), [0; 0]);
        // News between two looks is not lost, and is asked about once.
        assert_eq!(run(&mut Watch::default(), from, 600, |ms| ms == 1010, Step::Remake, true), [4500]);
        // A series is asked about after its end, one without an end never.
        assert_eq!(run(&mut Watch::default(), from, 600, |ms| ms <= 60_000 && ms % 1000 == 0, Step::Remake, true), [63_000]);
        assert_eq!(run(&mut Watch::default(), from, 3600, |ms| ms % 2000 == 0, Step::Remake, true), [0; 0]);
        // One whose steps are each let settle does not remake the swapchain at each.
        let slow = run(&mut Watch::default(), from, 3600, |ms| ms % 5000 == 0, Step::Remake, true);
        assert!(slow.len() > 1 && slow.windows(2).all(|w| w[1] - w[0] >= 60_000), "{slow:?}");
    }

    #[test]
    fn an_output_that_fails_to_say_is_asked_a_few_times_more() {
        let from = Instant::now();
        let mut watch = Watch::default();
        watch.told(from, false);
        assert_eq!(run(&mut watch, from, 3600, |_| false, Step::Keep, false), [3000, 9000, 21_000, 45_000, 93_000]);
        // News makes it worth asking again.
        let later = from + Duration::from_secs(3600);
        assert_eq!(run(&mut watch, later, 10, |ms| ms == 0, Step::Keep, true), [3000]);
        assert!(watch.failed.is_none());
    }

    #[test]
    fn only_another_conversion_remakes_the_swapchain() {
        let told = described(DISPLAY);
        let used = (Conversion::for_output(&told).unwrap(), told);
        assert_eq!(step(Some(&used), Some(&told)), Step::Keep);
        assert_eq!(step(Some(&used), None), Step::Keep);
        assert_eq!(step(None, None), Step::Keep);

        let mut dimmer = told;
        (dimmer.luminance.max, dimmer.luminance.reference) = (Some(100.0), Some(100.0));
        assert_eq!(step(Some(&used), Some(&dimmer)), Step::Declare);
        assert_eq!(step(Some(&used), Some(&Description { target_primaries: Some(BT709), ..told })), Step::Declare);

        let mut refused = told;
        refused.luminance.transfer = Some(11);
        assert_eq!(step(Some(&used), Some(&described(BT709))), Step::Remake);
        assert_eq!(step(Some(&used), Some(&refused)), Step::Remake);
        assert_eq!(step(None, Some(&told)), Step::Remake);
        assert_eq!(step(None, Some(&refused)), Step::Keep);
    }
}
