//! What the compositor says the display can show, from `wp_color_manager_v1` (color-management-v1): the image
//! description of the output the title is shown on. An output's description, unlike a surface's preferred one, needs
//! no window: the title asks before its window is made, and a surface on no output gets the compositor's SDR default.
//! Before the window is on an output there may be several it can open on; each is then described.
//!
//! The query runs on its own event queue and its own registry, dispatched by the thread that asks, so it neither
//! waits on nor disturbs the event thread.
//!
//! [`OutputColour`] keeps such a query open for the title's window, and declares its surface with the output's own
//! description (`display.output_colour`).

use std::cell::Cell;
use std::ffi::{CStr, c_int, c_void};
use std::ptr;
use wayland_protocols::wp::color_management::v1::client::{
    wp_color_management_output_v1 as output, wp_color_management_surface_v1 as surface,
    wp_color_manager_v1 as manager,
    wp_image_description_info_v1 as info, wp_image_description_v1 as description,
};

use super::{Display, Wayland, WlArgument, WlMessage, WlProxy, interface};
use wayland_client::protocol::{wl_display, wl_registry};

/// Roundtrips allowed for each answer; a compositor answers in one.
const ROUNDTRIPS: usize = 4;

/// The luminances of an output's image description, in cd/m² (nits). An event the compositor did not send is None.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Luminance {
    /// `luminances`: the primary colour volume's range and its reference white.
    pub min: Option<f32>,
    pub max: Option<f32>,
    pub reference: Option<f32>,
    /// `target_luminance`: the range the description targets, the display's own (ST 2086's mastering display).
    pub target_min: Option<f32>,
    pub target_max: Option<f32>,
    /// `target_max_cll` and `target_max_fall` (CTA-861-H); 0 is "unknown", given as None.
    pub max_cll: Option<f32>,
    pub max_fall: Option<f32>,
    /// `tf_named`: wp_color_manager_v1.transfer_function.
    pub transfer: Option<u32>,
}

/// `wp_color_manager_v1.transfer_function.gamma22`: a pure 2.2 power.
pub const GAMMA22: u32 = manager::TransferFunction::Gamma22 as u32;

/// An output's image description, as far as a picture converted for it needs to know.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Description {
    pub luminance: Luminance,
    /// `primaries`: the CIE 1931 xy of red, green, blue and white.
    pub primaries: Option<[[f64; 2]; 4]>,
    /// `target_primaries`: those of the colours the description targets.
    pub target_primaries: Option<[[f64; 2]; 4]>,
}

/// What the dispatchers fill in: touched only by the asking thread, the one that dispatches the query's queue.
struct Query {
    wl: &'static Wayland,
    manager: Cell<*mut WlProxy>,
    /// Some(Ok) once the description is ready, Some(Err) once it failed.
    ready: Cell<Option<Result<(), u32>>>,
    done: Cell<bool>,
    luminance: Cell<Luminance>,
    primaries: Cell<Option<[[f64; 2]; 4]>>,
    target_primaries: Cell<Option<[[f64; 2]; 4]>>,
    /// The output says its image description is another one now.
    changed: Cell<bool>,
}

impl Query {
    fn new(wl: &'static Wayland) -> Self {
        Self {
            wl,
            manager: Cell::new(ptr::null_mut()),
            ready: Cell::new(None),
            done: Cell::new(false),
            luminance: Cell::new(Luminance::default()),
            primaries: Cell::new(None),
            target_primaries: Cell::new(None),
            changed: Cell::new(false),
        }
    }
}

unsafe fn query<'a>(data: *const c_void) -> &'a Query {
    // SAFETY: `data` is the `Query` the asking thread keeps alive across every dispatch of its queue.
    unsafe { &*data.cast::<Query>() }
}

unsafe extern "C" fn dispatch_registry(
    data: *const c_void,
    registry: *mut c_void,
    opcode: u32,
    _msg: *const WlMessage,
    args: *mut WlArgument,
) -> c_int {
    // wl_registry.global(name, interface, version); global_remove is 1.
    if opcode != wl_registry::EVT_GLOBAL_OPCODE as u32 {
        return 0;
    }
    let q = unsafe { query(data) };
    let wl = q.wl;
    // SAFETY: libwayland passes `global`'s arguments as the protocol types them.
    let (name, advertised) = unsafe { ((*args).u, (*args.add(1)).s) };
    if advertised.is_null()
        || !q.manager.get().is_null()
        || unsafe { CStr::from_ptr(advertised) }.to_bytes() != b"wp_color_manager_v1"
    {
        return 0;
    }
    // SAFETY: `registry` is the live query registry; the interface is `'static`.
    let manager = unsafe { wl.bind(registry, name, interface::<manager::WpColorManagerV1>(), 1) };
    q.manager.set(manager);
    0
}

unsafe extern "C" fn dispatch_output(
    data: *const c_void,
    _target: *mut c_void,
    opcode: u32,
    _msg: *const WlMessage,
    _args: *mut WlArgument,
) -> c_int {
    if opcode as u16 == output::EVT_IMAGE_DESCRIPTION_CHANGED_OPCODE {
        unsafe { query(data) }.changed.set(true);
    }
    0
}

unsafe extern "C" fn dispatch_description(
    data: *const c_void,
    _target: *mut c_void,
    opcode: u32,
    _msg: *const WlMessage,
    args: *mut WlArgument,
) -> c_int {
    let q = unsafe { query(data) };
    match opcode as u16 {
        // SAFETY: `failed`'s first argument is its cause, a uint.
        description::EVT_FAILED_OPCODE => q.ready.set(Some(Err(unsafe { (*args).u }))),
        description::EVT_READY_OPCODE | description::EVT_READY2_OPCODE => q.ready.set(Some(Ok(()))),
        _ => {}
    }
    0
}

unsafe extern "C" fn dispatch_info(
    data: *const c_void,
    _target: *mut c_void,
    opcode: u32,
    _msg: *const WlMessage,
    args: *mut WlArgument,
) -> c_int {
    let q = unsafe { query(data) };
    // SAFETY: libwayland passes each event's arguments as the protocol types them.
    let arg = |k: usize| unsafe { (*args.add(k)).u };
    let mut l = q.luminance.get();
    let nits = |v: u32| Some(v as f32);
    let known = |v: u32| (v > 0).then_some(v as f32);
    match opcode as u16 {
        info::EVT_DONE_OPCODE => q.done.set(true),
        info::EVT_ICC_FILE_OPCODE => {
            // SAFETY: the event hands the fd over; nothing here reads it.
            unsafe { libc::close((*args).h) };
        }
        info::EVT_PRIMARIES_OPCODE | info::EVT_TARGET_PRIMARIES_OPCODE => {
            // SAFETY: both have eight ints, in millionths.
            let xy = |k: usize| f64::from(unsafe { (*args.add(k)).i }) / 1e6;
            let told = if opcode as u16 == info::EVT_PRIMARIES_OPCODE { &q.primaries } else { &q.target_primaries };
            told.set(Some([0, 2, 4, 6].map(|k| [xy(k), xy(k + 1)])));
        }
        info::EVT_TF_NAMED_OPCODE => l.transfer = Some(arg(0)),
        info::EVT_LUMINANCES_OPCODE => {
            l.min = Some(arg(0) as f32 / 10_000.0);
            l.max = nits(arg(1));
            l.reference = nits(arg(2));
        }
        info::EVT_TARGET_LUMINANCE_OPCODE => {
            l.target_min = Some(arg(0) as f32 / 10_000.0);
            l.target_max = nits(arg(1));
        }
        info::EVT_TARGET_MAX_CLL_OPCODE => l.max_cll = known(arg(0)),
        info::EVT_TARGET_MAX_FALL_OPCODE => l.max_fall = known(arg(0)),
        _ => {}
    }
    q.luminance.set(l);
    0
}

/// The proxies a query makes, destroyed in reverse on every path out.
struct Made<'a> {
    display: &'a Display,
    queue: *mut c_void,
    wrapper: *mut c_void,
    registry: *mut WlProxy,
    manager: *mut WlProxy,
    output: *mut WlProxy,
    description: *mut WlProxy,
    info: *mut WlProxy,
}

impl<'a> Made<'a> {
    /// A queue and a registry of the query's own, and the colour manager bound on them.
    ///
    /// # Safety
    /// `q` stays where it is until what this returns is dropped: the proxies' dispatchers write to it.
    unsafe fn open(display: &'a Display, q: &Query) -> Result<Self, String> {
        let wl = display.wl;
        let data = ptr::from_ref(q).cast::<c_void>();
        // SAFETY: `display.display` is live for `display`; every proxy made here is destroyed with `made`, before
        // `q` goes, so no dispatcher runs with a dangling `data`.
        unsafe {
            let queue = (wl.display_create_queue)(display.display);
            if queue.is_null() {
                return Err("wl_display_create_queue failed".into());
            }
            let mut made = Self {
                display,
                queue,
                wrapper: ptr::null_mut(),
                registry: ptr::null_mut(),
                manager: ptr::null_mut(),
                output: ptr::null_mut(),
                description: ptr::null_mut(),
                info: ptr::null_mut(),
            };
            made.wrapper = (wl.proxy_create_wrapper)(display.display);
            if made.wrapper.is_null() {
                return Err("wl_proxy_create_wrapper failed".into());
            }
            (wl.proxy_set_queue)(made.wrapper, queue);
            let mut args = [WlArgument { o: ptr::null() }];
            made.registry = wl.send(
                made.wrapper,
                wl_display::REQ_GET_REGISTRY_OPCODE,
                interface::<wl_registry::WlRegistry>(),
                &mut args,
            );
            if made.registry.is_null() {
                return Err("wl_display_get_registry failed".into());
            }
            (wl.proxy_add_dispatcher)(made.registry, dispatch_registry, data, ptr::null_mut());
            if (wl.display_roundtrip_queue)(display.display, queue) < 0 {
                return Err("the globals roundtrip failed".into());
            }
            made.manager = q.manager.get();
            if made.manager.is_null() {
                return Err("the compositor offers no wp_color_manager_v1".into());
            }
            Ok(made)
        }
    }

    /// Asks for the image description of output `id` (`named` in messages) and what it says. The output's and the
    /// description's proxies stay until `release_output`.
    ///
    /// # Safety
    /// `q` is the query this was opened with.
    unsafe fn describe(&mut self, q: &Query, id: usize, named: &str) -> Result<Description, String> {
        let display = self.display;
        let wl = display.wl;
        let data = ptr::from_ref(q).cast::<c_void>();
        q.ready.set(None);
        q.done.set(false);
        q.luminance.set(Luminance::default());
        q.primaries.set(None);
        q.target_primaries.set(None);
        q.changed.set(false);
        // SAFETY: as in `open`.
        unsafe {
            self.output = {
                // Held until the request is sent, so the wl_output cannot be released under it.
                let p = display.inner.proxies.lock().unwrap_or_else(|e| e.into_inner());
                // An output's id is its proxy's address (`dispatch_output`).
                let wl_output = p
                    .outputs
                    .iter()
                    .copied()
                    .find(|&o| o as usize == id)
                    .ok_or("the output is gone")?;
                let mut a = [WlArgument { o: ptr::null() }, WlArgument { o: wl_output }];
                wl.send(
                    self.manager,
                    manager::REQ_GET_OUTPUT_OPCODE,
                    interface::<output::WpColorManagementOutputV1>(),
                    &mut a,
                )
            };
            if self.output.is_null() {
                return Err("get_output failed".into());
            }
            (wl.proxy_add_dispatcher)(self.output, dispatch_output, data, ptr::null_mut());
            let mut a = [WlArgument { o: ptr::null() }];
            self.description = wl.send(
                self.output,
                output::REQ_GET_IMAGE_DESCRIPTION_OPCODE,
                interface::<description::WpImageDescriptionV1>(),
                &mut a,
            );
            if self.description.is_null() {
                return Err("get_image_description failed".into());
            }
            (wl.proxy_add_dispatcher)(
                self.description,
                dispatch_description,
                data,
                ptr::null_mut(),
            );
            for _ in 0..ROUNDTRIPS {
                if q.ready.get().is_some() {
                    break;
                }
                if (wl.display_roundtrip_queue)(display.display, self.queue) < 0 {
                    return Err("the output description roundtrip failed".into());
                }
            }
            match q.ready.get() {
                Some(Ok(())) => {}
                Some(Err(cause)) => {
                    return Err(format!("the description of {named} failed (cause {cause})"));
                }
                None => {
                    return Err(format!(
                        "the compositor never made the description of {named} ready"
                    ));
                }
            }

            let mut a = [WlArgument { o: ptr::null() }];
            self.info = wl.send(
                self.description,
                description::REQ_GET_INFORMATION_OPCODE,
                interface::<info::WpImageDescriptionInfoV1>(),
                &mut a,
            );
            if self.info.is_null() {
                return Err("get_information failed".into());
            }
            (wl.proxy_add_dispatcher)(self.info, dispatch_info, data, ptr::null_mut());
            for _ in 0..ROUNDTRIPS {
                if q.done.get() {
                    break;
                }
                if (wl.display_roundtrip_queue)(display.display, self.queue) < 0 {
                    return Err("the description information roundtrip failed".into());
                }
            }
            if !q.done.get() {
                return Err(format!(
                    "the compositor never finished the description information of {named}"
                ));
            }
        }
        Ok(Description {
            luminance: q.luminance.get(),
            primaries: q.primaries.get(),
            target_primaries: q.target_primaries.get(),
        })
    }

    fn request(&self, proxy: *mut WlProxy, opcode: u16) {
        unsafe {
            self.display
                .inner
                .destroy_proxy(proxy, Some((opcode.into(), 1)))
        }
    }

    /// Destroys what was made for one output, the newest first: the next output's take their place.
    fn release_output(&mut self) {
        if !self.info.is_null() {
            // SAFETY: live and this query's own; `done` ended the info object on the compositor's side.
            unsafe { (self.display.wl.proxy_destroy)(self.info) };
        }
        self.request(self.description, description::REQ_DESTROY_OPCODE);
        self.request(self.output, output::REQ_DESTROY_OPCODE);
        (self.info, self.description, self.output) =
            (ptr::null_mut(), ptr::null_mut(), ptr::null_mut());
    }
}

impl Drop for Made<'_> {
    fn drop(&mut self) {
        let wl = self.display.wl;
        self.release_output();
        self.request(self.manager, manager::REQ_DESTROY_OPCODE);
        // SAFETY: each is live and this query's own.
        unsafe {
            if !self.registry.is_null() {
                (wl.proxy_destroy)(self.registry);
            }
            if !self.wrapper.is_null() {
                (wl.proxy_wrapper_destroy)(self.wrapper);
            }
            (wl.display_flush)(self.display.display);
            if !self.queue.is_null() {
                (wl.event_queue_destroy)(self.queue);
            }
        }
    }
}

impl Display {
    /// The outputs the title's window may be shown on, with their names for the log.
    fn title_outputs(&self) -> Vec<(usize, String)> {
        let state = self.inner.state();
        let possible = state.possible_outputs(crate::settings::settings().fullscreen);
        possible
            .into_iter()
            .map(|id| (id, state.describe_output(id)))
            .collect()
    }

    /// The image description's luminances of each output the title's window may be shown on
    /// (`WindowState::possible_outputs`), with the output as the log names it. One where the window is on an output
    /// or is certain to open on one; else every output the compositor may place it on, for the asker to tell
    /// whether they agree: the answer is told to the title once, and one output's values taken for another's would
    /// be a guess.
    pub fn output_luminances(&self) -> Result<Vec<(Luminance, String)>, String> {
        let q = Query::new(self.wl);
        // SAFETY: `q` outlives `made`, declared after it.
        let mut made = unsafe { Made::open(self, &q) }?;
        let outputs = self.title_outputs();
        if outputs.is_empty() {
            return Err("no wl_output".into());
        }
        let mut described = Vec::with_capacity(outputs.len());
        for (id, named) in outputs {
            // SAFETY: the query `made` was opened with.
            let told = unsafe { made.describe(&q, id, &named) }?;
            described.push((told.luminance, named));
            made.release_output();
        }
        Ok(described)
    }
}

/// The colour of the output the title's window is on, and the window's surface declared with it: the compositor is
/// given the output's own image description, so it has nothing left to convert and may scan the window's images out
/// as they are. Whoever declares it converts the picture ([`Self::declare`]).
///
/// Used by the presenting thread alone, on a queue of its own.
pub struct OutputColour {
    // Dropped before `query`, which its proxies' dispatchers write to.
    made: Made<'static>,
    query: Box<Query>,
    surface: *mut WlProxy,
    colour_surface: *mut WlProxy,
    /// The output last asked about, or seen since.
    seen: Option<usize>,
    /// What it said, until there is news of it.
    told: Option<Result<(Description, String), String>>,
}

// SAFETY: its proxies are on its own queue, which only the thread that holds it dispatches; libwayland's requests may
// come from any thread.
unsafe impl Send for OutputColour {}

impl OutputColour {
    /// `surface`: the title's `wl_surface`, which outlives this.
    pub(crate) fn open(display: &'static Display, surface: *mut c_void) -> Result<Self, String> {
        let query = Box::new(Query::new(display.wl));
        // SAFETY: the boxed query stays in place, and is dropped after `made`.
        let made = unsafe { Made::open(display, &query) }?;
        Ok(Self { made, query, surface, colour_surface: ptr::null_mut(), seen: None, told: None })
    }

    /// The description of the output the window is on: the one last told, a failure too, unless [`Self::news`] came since.
    pub fn describe(&mut self) -> Result<(Description, String), String> {
        if self.told.is_none() {
            self.made.release_output();
            let told = self.ask();
            self.told = Some(told);
        }
        self.told.clone().expect("just asked")
    }

    /// [`Self::describe`], asking the compositor whatever was told before. What the surface was declared with stays:
    /// it keeps its own copy.
    pub fn describe_again(&mut self) -> Result<(Description, String), String> {
        self.told = None;
        self.describe()
    }

    fn ask(&mut self) -> Result<(Description, String), String> {
        self.seen = None;
        let outputs = self.made.display.title_outputs();
        let (id, named) = match <[_; 1]>::try_from(outputs) {
            Ok([only]) => only,
            Err(outputs) if outputs.is_empty() => return Err("no wl_output".into()),
            Err(_) => return Err("the window is not on an output yet".into()),
        };
        self.seen = Some(id);
        // SAFETY: the query `made` was opened with.
        let told = unsafe { self.made.describe(&self.query, id, &named) }?;
        Ok((told, named))
    }

    /// Whether, since this or `describe` was last called, the output's description changed or the window went to
    /// another output. It takes locks, so not for every frame: events wait in the queue until it is called.
    pub fn news(&mut self) -> bool {
        let display = self.made.display;
        // SAFETY: both live; no other thread dispatches this queue.
        unsafe { (display.wl.display_dispatch_queue_pending)(display.display, self.made.queue) };
        let mut news = self.query.changed.take();
        let possible = display.inner.state().possible_outputs(crate::settings::settings().fullscreen);
        if let [only] = possible[..]
            && self.seen != Some(only)
        {
            self.seen = Some(only);
            news = true;
        }
        if news {
            self.told = None;
        }
        news
    }

    /// Declares the window's surface with the description last told, from its next commit on. No other colour surface
    /// may exist for it, the Vulkan driver's included: a second one is a protocol error, which ends the connection.
    pub fn declare(&mut self) -> Result<(), String> {
        if !matches!(self.told, Some(Ok(_))) || self.made.description.is_null() {
            return Err("no description to declare".into());
        }
        let wl = self.made.display.wl;
        // SAFETY: the manager, the surface and the ready description are live.
        unsafe {
            if self.colour_surface.is_null() {
                let mut a = [WlArgument { o: ptr::null() }, WlArgument { o: self.surface }];
                self.colour_surface = wl.send(
                    self.made.manager,
                    manager::REQ_GET_SURFACE_OPCODE,
                    interface::<surface::WpColorManagementSurfaceV1>(),
                    &mut a,
                );
                if self.colour_surface.is_null() {
                    return Err("get_surface failed".into());
                }
            }
            let mut a = [
                WlArgument { o: self.made.description },
                WlArgument { u: manager::RenderIntent::Perceptual as u32 },
            ];
            wl.send(
                self.colour_surface,
                surface::REQ_SET_IMAGE_DESCRIPTION_OPCODE,
                ptr::null(),
                &mut a,
            );
        }
        Ok(())
    }

    /// Takes the declaration back, from the surface's next commit on, and leaves the surface free for the driver's own.
    pub fn withdraw(&mut self) {
        self.made.request(self.colour_surface, surface::REQ_DESTROY_OPCODE);
        self.colour_surface = ptr::null_mut();
    }
}

impl Drop for OutputColour {
    fn drop(&mut self) {
        self.withdraw();
    }
}
