//! libmpv 2 client and software render interfaces. Only the player thread uses
//! the client handle. The scoped renderer owns the render context until exit.
#![allow(unsafe_code)]
use libloading::Library;
use rv_app::VideoTransportState;
use rv_domain::{AppError, DomainResult, VideoDecoder, VideoFrameYuv, VideoTrackInfo};
use std::{
    ffi::{c_char, c_void, CStr, CString},
    path::Path,
    ptr,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, OnceLock,
    },
    thread,
    time::{Duration, Instant},
};

type Handle = *mut c_void;
type Result<T> = std::result::Result<T, String>;
type Wake = Arc<dyn Fn() + Send + Sync>;
#[repr(C)]
struct Param {
    kind: i32,
    data: Handle,
}
const END: Param = Param {
    kind: 0,
    data: ptr::null_mut(),
};
type Callback = unsafe extern "C" fn(Handle);

// Function pointers follow mpv/client.h and mpv/render.h. Symbols remain
// valid for the process lifetime, including during asynchronous shutdown.
macro_rules! api{
($($name:ident:($($arg:ty),*) -> $out:ty),*)=>{
struct Api{_lib:Library,$($name:unsafe extern "C" fn($($arg),*)->$out),*}
impl Api{
fn load()->Result<Self>{
#[cfg(windows)]
let file=std::env::current_exe().map_err(|e|e.to_string())?.with_file_name("libmpv-2.dll");
#[cfg(not(windows))]
let file="libmpv.so.2";
unsafe{
let lib=Library::new(file).map_err(|e|format!("libmpv 2: {e}"))?;
let version=lib.get::<unsafe extern "C" fn()->std::ffi::c_ulong>(b"mpv_client_api_version").map_err(|e|e.to_string())?();
if version>>16!=2{return Err("Unsupported libmpv ABI".into());}
Ok(Self{$($name:*lib.get(concat!("mpv_",stringify!($name)).as_bytes()).map_err(|e|e.to_string())?),*,_lib:lib})
}
}
}
}}
api! {
create:()->Handle,
initialize:(Handle)->i32,
terminate_destroy:(Handle)->(),
set_option_string:(Handle,*const c_char,*const c_char)->i32,
set_property_string:(Handle,*const c_char,*const c_char)->i32,
command:(Handle,*const *const c_char)->i32,
get_property:(Handle,*const c_char,i32,Handle)->i32,
get_property_string:(Handle,*const c_char)->*mut c_char,
free:(Handle)->(),
wait_event:(Handle,f64)->*const i32,
render_context_create:(*mut Handle,Handle,*mut Param)->i32,
render_context_set_update_callback:(Handle,Option<Callback>,Handle)->(),
render_context_update:(Handle)->u64,
render_context_render:(Handle,*mut Param)->i32,
render_context_free:(Handle)->()
}

struct Client {
    api: &'static Api,
    h: Handle,
}

#[test]
#[ignore = "requires libmpv 2 and RV_TEST_VIDEO pointing at a three-second 320x240 fixture with audio"]
fn native_playback() {
    let path = std::path::PathBuf::from(std::env::var_os("RV_TEST_VIDEO").unwrap());
    let track = Probe.probe(&path).unwrap();
    assert_eq!((track.width, track.height), (320, 240));
    assert!(track.has_audio);
    let mut registry = rv_codecs::CodecRegistry::with_defaults();
    registry.register_video_decoder(Arc::new(Probe));
    let media = registry.decode_file(&path).unwrap();
    let card = poster(&media, 160).unwrap();
    assert_eq!((card.width, card.height), (160, 120));
    assert!(card.rgba.as_chunks::<4>().0.iter().any(|p| p[0] != p[1]));
    let mut v = VideoTransportState::new(track.clone(), 50, true);
    let s = Shared {
        output: Mutex::default(),
        controls: Mutex::new((&v).into()),
        stop: AtomicBool::new(false),
        wake: Arc::new(|| {}),
    };
    thread::scope(|scope| {
        let worker = scope.spawn(|| play(&s, &path, &track));
        struct Stop<'a>(&'a AtomicBool);
        impl Drop for Stop<'_> {
            fn drop(&mut self) {
                self.0.store(true, Ordering::Release);
            }
        }
        let _stop = Stop(&s.stop);
        let wait = |min| {
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                if worker.is_finished() {
                    return false;
                }
                let mut out = s.output.lock().unwrap();
                if out.position.is_some_and(|p| p >= min) && out.frame.is_some() {
                    let frame = out.frame.take().unwrap();
                    assert_eq!(frame.len(), 320 * 240 * 4);
                    assert!(frame.as_chunks::<4>().0.iter().all(|p| p[3] == 255));
                    assert!(frame.as_chunks::<4>().0.iter().any(|p| p[0] != p[1]));
                    return true;
                }
                drop(out);
                if Instant::now() > deadline {
                    return false;
                }
                thread::sleep(Duration::from_millis(10));
            }
        };
        let started = wait(120);
        if started {
            v.playing = false;
            v.set_volume(70);
            *s.controls.lock().unwrap() = Controls {
                seek: Some(1500),
                ..(&v).into()
            };
            assert!(wait(1400));
            thread::sleep(Duration::from_millis(100));
            assert!(s.output.lock().unwrap().position.unwrap() < 1600);
            v.playing = true;
            v.speed = rv_domain::PlaybackSpeed::Double;
            *s.controls.lock().unwrap() = (&v).into();
            assert!(wait(1900));
        }
        s.stop.store(true, Ordering::Release);
        worker.thread().unpark();
        worker.join().unwrap().unwrap();
        assert!(started);
    });
}
impl Drop for Client {
    fn drop(&mut self) {
        unsafe { (self.api.terminate_destroy)(self.h) }
    }
}
fn check(rc: i32) -> Result<()> {
    if rc < 0 {
        Err(format!("libmpv error {rc}"))
    } else {
        Ok(())
    }
}
impl Client {
    fn new(probe: bool) -> Result<Self> {
        static API: OnceLock<Result<Api>> = OnceLock::new();
        let api = API.get_or_init(Api::load).as_ref().map_err(Clone::clone)?;
        let h = unsafe { (api.create)() };
        if h.is_null() {
            return Err("mpv_create failed".into());
        }
        let c = Self { api, h };
        if probe || cfg!(test) {
            check(unsafe { (api.set_option_string)(h, c"ao".as_ptr(), c"null".as_ptr()) })?;
        }
        for (name, value) in [
            (c"config", c"no"),
            (c"load-scripts", c"no"),
            (c"ytdl", c"no"),
            (c"pause", c"yes"),
            (c"keep-open", c"yes"),
            (c"vo", if probe { c"null" } else { c"libmpv" }),
        ] {
            check(unsafe { (api.set_option_string)(h, name.as_ptr(), value.as_ptr()) })?;
        }
        check(unsafe { (api.initialize)(h) })?;
        Ok(c)
    }
    fn command(&self, args: &[&CStr]) -> Result<()> {
        let mut argv: Vec<_> = args.iter().map(|s| s.as_ptr()).collect();
        argv.push(ptr::null());
        check(unsafe { (self.api.command)(self.h, argv.as_ptr()) })
    }
    fn set(&self, key: &CStr, value: &str) -> Result<()> {
        let value = CString::new(value).map_err(|e| e.to_string())?;
        check(unsafe { (self.api.set_property_string)(self.h, key.as_ptr(), value.as_ptr()) })
    }
    fn string(&self, key: &CStr) -> String {
        unsafe {
            let p = (self.api.get_property_string)(self.h, key.as_ptr());
            if p.is_null() {
                return String::new();
            }
            let s = CStr::from_ptr(p).to_string_lossy().into_owned();
            (self.api.free)(p.cast());
            s
        }
    }
    fn number(&self, key: &CStr) -> Option<f64> {
        let mut val = 0f64;
        let ok = unsafe {
            (self.api.get_property)(self.h, key.as_ptr(), 5, ptr::from_mut(&mut val).cast())
        };
        (ok >= 0 && val.is_finite()).then_some(val)
    }
    fn event(&self, timeout: f64) -> i32 {
        // mpv_event starts with mpv_event_id. Read it before the next wait.
        unsafe { *(self.api.wait_event)(self.h, timeout) }
    }
    fn open(&self, path: &Path) -> Result<()> {
        let absolute = std::path::absolute(path).map_err(|e| e.to_string())?;
        let path = CString::new(absolute.to_str().ok_or("Unsupported video path")?)
            .map_err(|e| e.to_string())?;
        self.command(&[c"loadfile", &path])?;
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(10) {
            match self.event(0.05) {
                // PLAYBACK_RESTART follows the first decoded frame. FILE_LOADED is too
                // early for display dimensions, rotation and audio stream parameters.
                21 => return Ok(()),
                1 | 7 => return Err("Video load failed".into()),
                _ => {}
            }
        }
        Err("Video load timed out".into())
    }
}
pub(crate) struct Probe;
impl VideoDecoder for Probe {
    fn name(&self) -> &'static str {
        "libmpv"
    }
    fn can_decode_video(&self, _: &Path) -> bool {
        true
    }
    fn probe(&self, path: &Path) -> DomainResult<VideoTrackInfo> {
        let error = |reason| AppError::DecodeFailed {
            path: path.to_owned(),
            reason,
        };
        let c = Client::new(true).map_err(error)?;
        c.open(path).map_err(error)?;
        let width = c.number(c"dwidth").unwrap_or_default() as u32;
        let height = c.number(c"dheight").unwrap_or_default() as u32;
        if width == 0 || height == 0 || u64::from(width) * u64::from(height) > 64_000_000 {
            return Err(error("Invalid video dimensions".into()));
        }
        let fps = c.number(c"container-fps").unwrap_or(30.);
        let duration = c.number(c"duration").unwrap_or_default();
        Ok(VideoTrackInfo {
            width,
            height,
            fps: fps as f32,
            duration_ms: (duration * 1000.).round() as u64,
            frame_count: (duration * fps).round() as u64,
            codec_name: c.string(c"video-codec"),
            has_audio: !c.string(c"audio-codec").is_empty(),
        })
    }
    fn decode_frame_at(&self, _: &Path, _: u64) -> DomainResult<VideoFrameYuv> {
        Err(AppError::UnsupportedFormat(
            "Playback supplies RGBA frames".into(),
        ))
    }
}

#[derive(Default)]
pub(crate) struct Output {
    pub frame: Option<Arc<[u8]>>,
    pub position: Option<u64>,
    pub ended: bool,
    pub error: Option<String>,
}
#[derive(Clone, PartialEq)]
struct Controls {
    playing: bool,
    volume: u8,
    muted: bool,
    speed: f32,
    seek: Option<u64>,
}
impl From<&VideoTransportState> for Controls {
    fn from(v: &VideoTransportState) -> Self {
        Self {
            playing: v.playing,
            volume: v.volume_pct,
            muted: v.muted,
            speed: v.speed.multiplier(),
            seek: None,
        }
    }
}
struct Shared {
    output: Mutex<Output>,
    controls: Mutex<Controls>,
    stop: AtomicBool,
    wake: Wake,
}
pub(crate) struct Player {
    shared: Arc<Shared>,
    pub media: Arc<rv_domain::MediaContent>,
}
impl Drop for Player {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Release);
    }
}
impl Player {
    pub fn start(media: Arc<rv_domain::MediaContent>, v: &VideoTransportState, wake: Wake) -> Self {
        let shared = Arc::new(Shared {
            output: Mutex::default(),
            controls: Mutex::new(v.into()),
            stop: AtomicBool::new(false),
            wake,
        });
        let info = v.track.clone();
        let s = shared.clone();
        let path = media.metadata().unwrap().path.clone();
        if let Err(e) = thread::Builder::new()
            .name("rv-playback".into())
            .spawn(move || {
                if let Err(e) = play(&s, &path, &info) {
                    s.output.lock().unwrap().error = Some(e);
                    (s.wake)();
                }
            })
        {
            shared.output.lock().unwrap().error = Some(e.to_string());
            (shared.wake)();
        }
        Self { shared, media }
    }
    pub fn sync(&self, v: &VideoTransportState, seek: bool) {
        let mut desired = self.shared.controls.lock().unwrap();
        let pending = if seek {
            Some(v.position_ms)
        } else {
            desired.seek
        };
        *desired = v.into();
        desired.seek = pending;
    }
    pub fn take(&self) -> Output {
        std::mem::take(&mut *self.shared.output.lock().unwrap())
    }
}

// The update callback only signals the scoped render thread. Its boxed
// Thread remains alive through callback deregistration and context destruction.
unsafe extern "C" fn notify(data: Handle) {
    unsafe { (&*data.cast::<thread::Thread>()).unpark() }
}
struct Context {
    h: Handle,
    api: &'static Api,
    owner: Option<Box<thread::Thread>>,
}
// One transfer before first render. There are no concurrent render API calls.
unsafe impl Send for Context {}
impl Drop for Context {
    fn drop(&mut self) {
        unsafe {
            (self.api.render_context_set_update_callback)(self.h, None, ptr::null_mut());
            (self.api.render_context_free)(self.h);
        }
    }
}
impl Context {
    fn new(c: &Client) -> Result<Self> {
        let mut params = [
            Param {
                kind: 1,
                data: c"sw".as_ptr().cast_mut().cast(),
            },
            END,
        ];
        let mut h = ptr::null_mut();
        check(unsafe { (c.api.render_context_create)(&mut h, c.h, params.as_mut_ptr()) })?;
        Ok(Self {
            h,
            api: c.api,
            owner: None,
        })
    }
    fn run(mut self, s: &Shared, track: &VideoTrackInfo) -> Result<()> {
        let owner = self.owner.insert(Box::new(thread::current()));
        unsafe {
            (self.api.render_context_set_update_callback)(
                self.h,
                Some(notify),
                ptr::from_mut(owner.as_mut()).cast(),
            )
        };
        let mut size = [track.width as i32, track.height as i32];
        let mut stride = track.width as usize * 4;
        let len = stride * track.height as usize;
        while !s.stop.load(Ordering::Acquire) {
            if unsafe { (self.api.render_context_update)(self.h) } & 1 == 0 {
                thread::park_timeout(Duration::from_millis(100));
                continue;
            }
            let mut pixels: Arc<[u8]> = unsafe { Arc::<[u8]>::new_zeroed_slice(len).assume_init() };
            let bytes = Arc::get_mut(&mut pixels).unwrap();
            if bytes.as_ptr().align_offset(4) != 0 {
                return Err("Unaligned render surface".into());
            }
            let mut params = [
                Param {
                    kind: 17,
                    data: size.as_mut_ptr().cast(),
                },
                Param {
                    kind: 18,
                    data: c"rgb0".as_ptr().cast_mut().cast(),
                },
                Param {
                    kind: 19,
                    data: ptr::from_mut(&mut stride).cast(),
                },
                Param {
                    kind: 20,
                    data: bytes.as_mut_ptr().cast(),
                },
                END,
            ];
            check(unsafe { (self.api.render_context_render)(self.h, params.as_mut_ptr()) })?;
            for alpha in bytes.iter_mut().skip(3).step_by(4) {
                *alpha = 255;
            }
            s.output.lock().unwrap().frame = Some(pixels);
            (s.wake)();
        }
        Ok(())
    }
}
fn play(s: &Shared, path: &Path, info: &VideoTrackInfo) -> Result<()> {
    render_session(s, info, |client| control(client, s, path))
}

/// Render one paused frame at card resolution. Never start the audio device.
pub fn poster(media: &rv_domain::MediaContent, side: u32) -> Option<rv_domain::DecodedImage> {
    let rv_domain::MediaContent::Video {
        track, metadata, ..
    } = media
    else {
        return None;
    };
    let mut track = track.clone();
    let scale = (side as f64 / track.width.max(track.height) as f64).min(1.);
    track.width = ((track.width as f64 * scale).round() as u32).max(1);
    track.height = ((track.height as f64 * scale).round() as u32).max(1);
    let state = VideoTransportState::new(track.clone(), 0, true);
    let s = Shared {
        output: Mutex::default(),
        controls: Mutex::new((&state).into()),
        stop: AtomicBool::new(false),
        wake: Arc::new(|| {}),
    };
    render_session(&s, &track, |c| {
        c.set(c"audio", "no")?;
        c.open(&metadata.path)?;
        let deadline = Instant::now() + Duration::from_secs(2);
        while s.output.lock().unwrap().frame.is_none() && Instant::now() < deadline {
            c.event(0.01);
        }
        Ok(())
    })
    .ok()?;
    let rgba = s.output.into_inner().ok()?.frame?;
    let (width, height) = (track.width, track.height);
    let mut metadata = metadata.clone();
    metadata.width = width;
    metadata.height = height;
    Some(rv_domain::DecodedImage {
        width,
        height,
        rgba,
        metadata,
    })
}

fn render_session(
    s: &Shared,
    info: &VideoTrackInfo,
    client: impl FnOnce(&Client) -> Result<()>,
) -> Result<()> {
    let c = Client::new(false)?;
    let context = Context::new(&c)?;
    thread::scope(|scope| {
        let renderer = scope.spawn(move || {
            let r = context.run(s, info);
            s.stop.store(true, Ordering::Release);
            r
        });
        let result = client(&c);
        s.stop.store(true, Ordering::Release);
        renderer.thread().unpark();
        renderer.join().map_err(|_| "Renderer stopped")??;
        result
    })
}
fn control(c: &Client, s: &Shared, path: &Path) -> Result<()> {
    c.open(path)?;
    let mut prev: Option<Controls> = None;
    let mut ended = false;
    while !s.stop.load(Ordering::Acquire) {
        let mut ctrl = {
            let mut lock = s.controls.lock().unwrap();
            let value = lock.clone();
            lock.seek = None;
            value
        };
        if prev.as_ref() != Some(&ctrl) {
            c.set(c"mute", if ctrl.muted { "yes" } else { "no" })?;
            c.set(c"volume", &ctrl.volume.to_string())?;
            c.set(c"speed", &ctrl.speed.to_string())?;
            if let Some(ms) = ctrl.seek.take() {
                let seconds = CString::new((ms as f64 / 1000.).to_string()).unwrap();
                c.command(&[c"seek", &seconds, c"absolute+exact"])?;
                ended = false;
            }
            c.set(c"pause", if ctrl.playing { "no" } else { "yes" })?;
            prev = Some(ctrl);
        }
        match c.event(0.015) {
            1 | 7 => return Err("Playback stopped unexpectedly".into()),
            _ => {}
        }
        if let Some(seconds) = c.number(c"time-pos") {
            s.output.lock().unwrap().position = Some((seconds * 1000.) as u64);
        }
        if !ended && c.string(c"eof-reached") == "yes" {
            ended = true;
            s.output.lock().unwrap().ended = true;
            (s.wake)();
        }
    }
    Ok(())
}
