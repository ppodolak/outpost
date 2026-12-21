//! Images, GIFs and files (ADR-0015): fetching, decoding with limits,
//! terminal graphics protocols, saving and opening attachments.

use std::collections::HashMap;
use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use image::codecs::gif::{GifDecoder, GifEncoder, Repeat};
use image::{
    AnimationDecoder, DynamicImage, Frame, ImageFormat, ImageReader, Limits, Rgba, RgbaImage,
};
use outpost_core::model::Attachment;
use outpost_core::{Error, Result, paths};
use ratatui_image::picker::{Picker, ProtocolType};
use ratatui_image::protocol::StatefulProtocol;

const MAX_BYTES: usize = 25 * 1024 * 1024;
const MAX_SIDE: u32 = 8_000;
const MAX_FRAMES: usize = 300;
/// Slowest frame interval the viewer will play at: 15 fps.
const MIN_FRAME: Duration = Duration::from_millis(66);

pub struct Decoded {
    pub frames: Vec<(DynamicImage, Duration)>,
}

impl Decoded {
    pub fn animated(&self) -> bool {
        self.frames.len() > 1
    }
}

fn limits() -> Limits {
    let mut l = Limits::default();
    l.max_image_width = Some(MAX_SIDE);
    l.max_image_height = Some(MAX_SIDE);
    l.max_alloc = Some(512 * 1024 * 1024);
    l
}

/// Decodes PNG, JPEG, GIF or WebP from untrusted bytes, refusing anything
/// over the size limits before the pixels are allocated.
/// An avatar as a circle: the centre square, corners made transparent.
pub fn round(d: Decoded) -> Decoded {
    let frames = d
        .frames
        .into_iter()
        .map(|(img, delay)| {
            let side = img.width().min(img.height());
            let mut sq = img
                .crop_imm(
                    (img.width() - side) / 2,
                    (img.height() - side) / 2,
                    side,
                    side,
                )
                .to_rgba8();
            let r = side as f32 / 2.0;
            for (x, y, px) in sq.enumerate_pixels_mut() {
                let (dx, dy) = (x as f32 + 0.5 - r, y as f32 + 0.5 - r);
                // A pixel of soft edge so the circle is not jagged.
                let cover = (r - (dx * dx + dy * dy).sqrt()).clamp(0.0, 1.0);
                px[3] = (f32::from(px[3]) * cover) as u8;
            }
            (DynamicImage::ImageRgba8(sq), delay)
        })
        .collect();
    Decoded { frames }
}

pub fn decode(bytes: &[u8]) -> Result<Decoded> {
    if bytes.len() > MAX_BYTES {
        return Err(Error::Config("image larger than 25 MB".into()));
    }
    let bad = |e: image::ImageError| Error::Config(format!("cannot decode image: {e}"));
    let format = image::guess_format(bytes).map_err(bad)?;
    if format == ImageFormat::Gif {
        let mut decoder = GifDecoder::new(Cursor::new(bytes)).map_err(bad)?;
        image::ImageDecoder::set_limits(&mut decoder, limits()).map_err(bad)?;
        let mut frames = Vec::new();
        for frame in decoder.into_frames().take(MAX_FRAMES) {
            let frame = frame.map_err(bad)?;
            let (num, den) = frame.delay().numer_denom_ms();
            let delay =
                Duration::from_millis(u64::from(num) / u64::from(den.max(1))).max(MIN_FRAME);
            frames.push((DynamicImage::ImageRgba8(frame.into_buffer()), delay));
        }
        if frames.is_empty() {
            return Err(Error::Config("GIF has no frames".into()));
        }
        return Ok(Decoded { frames });
    }
    if !matches!(
        format,
        ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::WebP
    ) {
        return Err(Error::Config(format!(
            "unsupported image format {format:?}"
        )));
    }
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
    reader.limits(limits());
    let img = reader.decode().map_err(bad)?;
    Ok(Decoded {
        frames: vec![(img, Duration::ZERO)],
    })
}

/// A file name that is safe to create: no separators, control characters or
/// leading dots, at most 100 characters (kept from both ends).
pub fn safe_file_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c == '/' || c == '\\' || c.is_control() {
                '_'
            } else {
                c
            }
        })
        .collect();
    let cleaned = cleaned.trim().trim_start_matches('.').to_owned();
    let chars: Vec<char> = cleaned.chars().collect();
    let out = if chars.len() > 100 {
        let head: String = chars[..60].iter().collect();
        let tail: String = chars[chars.len() - 39..].iter().collect();
        format!("{head}…{tail}")
    } else {
        cleaned
    };
    if out.is_empty() {
        "attachment".into()
    } else {
        out
    }
}

/// `dir/stem-<stamp>.ext`, with `-2`, `-3`… if taken. Created atomically so
/// an existing file is never overwritten.
fn create_unique(dir: &Path, name: &str, stamp: &str) -> Result<(PathBuf, std::fs::File)> {
    let name = safe_file_name(name);
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s.to_owned(), format!(".{e}")),
        _ => (name.clone(), String::new()),
    };
    for n in 1..1000 {
        let suffix = if n == 1 {
            String::new()
        } else {
            format!("-{n}")
        };
        let path = dir.join(format!("{stem}-{stamp}{suffix}{ext}"));
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(f) => return Ok((path, f)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.into()),
        }
    }
    Err(Error::Config("could not find a free file name".into()))
}

fn downloads_dir() -> PathBuf {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    let d = home.join("Downloads");
    if d.is_dir() { d } else { home }
}

/// What a click on the message list lands on.
#[derive(Debug, Clone)]
pub enum Click {
    File(Attachment),
    Url(String),
}

/// Opens a web or mail link with the default app. Other schemes (file:,
/// javascript:, app links) are refused: a message should not run things.
pub fn open_url(url: &str) -> Result<()> {
    let lower = url.to_ascii_lowercase();
    if !["https://", "http://", "mailto:"]
        .iter()
        .any(|p| lower.starts_with(p))
    {
        return Err(Error::Config(format!(
            "not opening {url}: only web and mail links"
        )));
    }
    let argv = outpost_core::platform::opener();
    Command::new(&argv[0])
        .args(&argv[1..])
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| Error::Config(format!("{}: {e}", argv[0])))?;
    Ok(())
}

pub struct Media {
    /// `None` when images are off: captions only.
    picker: Option<Picker>,
    demo: bool,
    decoded: HashMap<String, Option<Arc<Decoded>>>,
    thumbs: HashMap<String, Thumb>,
    viewer: Option<ViewerState>,
    /// Live downloads: images the UI wants and the disk cache lacks.
    wanted: Vec<Attachment>,
    inflight: std::collections::HashSet<String>,
    /// Where each thumbnail was drawn this frame, for mouse clicks.
    pub clickable: Vec<(ratatui::layout::Rect, Click)>,
    /// Where pictures were drawn this frame and the one before.
    pub images_now: Vec<ratatui::layout::Rect>,
    pub images_before: Vec<ratatui::layout::Rect>,
}

/// An inline image; GIFs keep playing while they are on screen.
struct Thumb {
    protocol: StatefulProtocol,
    frame: usize,
    next_at: Instant,
    /// Last time the chat drew it: off-screen GIFs stop asking for redraws.
    drawn_at: Instant,
}

/// Inline GIFs at most 10 frames a second: enough to read as motion,
/// cheap enough to re-send to the terminal.
const INLINE_FRAME_MIN: Duration = Duration::from_millis(100);

/// The image protocol a terminal speaks, by its `TERM_PROGRAM`, for
/// terminals that do not answer outpost's question at start (Warp, VS Code).
fn protocol_by_name(term_program: &str) -> Option<ProtocolType> {
    match term_program {
        "iTerm.app" | "WarpTerminal" | "WezTerm" | "vscode" | "mintty" => {
            Some(ProtocolType::Iterm2)
        }
        "ghostty" | "kitty" => Some(ProtocolType::Kitty),
        _ => None,
    }
}

/// File types the system opener would execute rather than display.
fn runs_when_opened(path: &std::path::Path) -> bool {
    const RUNS: &[&str] = &[
        "exe", "com", "bat", "cmd", "msi", "msix", "ps1", "vbs", "vbe", "js", "jse", "wsf", "scr",
        "hta", "lnk", "pif", "cpl", "jar", "app", "command", "tool", "sh", "terminal", "pkg",
        "dmg", "appimage", "desktop", "run",
    ];
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| RUNS.contains(&e.to_ascii_lowercase().as_str()))
}

/// `api.example.com` from `https://api.example.com:443/x?y`, lowercased.
fn host_of(url: &str) -> Option<String> {
    let rest = url.split_once("://")?.1;
    let authority = rest.split(['/', '?', '#']).next()?;
    let host = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    let host = host.split(':').next()?;
    (!host.is_empty()).then(|| host.to_ascii_lowercase())
}

/// Where a downloaded attachment is kept (ADR-0015 disk cache).
pub fn cached_path(a: &Attachment) -> PathBuf {
    paths::cache_dir().join("media").join(safe_file_name(&a.id))
}

/// A picture as a `.png` next to it, for notifiers: Inbox serves avatars as
/// WebP without an extension, which notification centres show as nothing.
pub fn as_png(path: &std::path::Path) -> Option<PathBuf> {
    let png = path.with_extension("round.png");
    if png.is_file() {
        return Some(png);
    }
    let img = image::ImageReader::open(path)
        .ok()?
        .with_guessed_format()
        .ok()?
        .decode()
        .ok()?;
    let round = round(Decoded {
        frames: vec![(img.thumbnail(256, 256), Duration::ZERO)],
    });
    round.frames[0]
        .0
        .save_with_format(&png, image::ImageFormat::Png)
        .ok()?;
    Some(png)
}

/// Downloads an attachment into the disk cache with the user's session.
pub async fn download(api: &outpost_core::graphql::Api, a: &Attachment) -> Result<PathBuf> {
    let url = a
        .url
        .as_deref()
        .ok_or_else(|| Error::Config(format!("{} has no download link", a.name)))?;
    let base = api.resolved().profile.api_url.trim_end_matches('/');
    let url = if url.starts_with("http") {
        url.to_owned()
    } else {
        format!("{base}/{}", url.trim_start_matches('/'))
    };
    // Only Inbox's own files get the session; a GIF from a picker service
    // (an address outside Inbox) is fetched without it.
    let own = host_of(&url).is_some() && host_of(&url) == host_of(base);
    let req = api.http().get(&url);
    let req = if own {
        api.credential(false).await?.apply(req)
    } else {
        req
    };
    let resp = req
        .send()
        .await?
        .error_for_status()
        .map_err(|e| Error::Server(e.to_string()))?;
    if resp
        .content_length()
        .is_some_and(|n| n as usize > MAX_BYTES)
    {
        return Err(Error::Config("file larger than 25 MB".into()));
    }
    let bytes = resp.bytes().await?;
    if bytes.len() > MAX_BYTES {
        return Err(Error::Config("file larger than 25 MB".into()));
    }
    let path = cached_path(a);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(&path, &bytes)?;
    Ok(path)
}

struct ViewerState {
    id: String,
    frame: usize,
    next_at: Instant,
    protocol: StatefulProtocol,
}

impl Media {
    pub fn new(picker: Option<Picker>, demo: bool) -> Self {
        Self {
            picker,
            demo,
            decoded: HashMap::new(),
            thumbs: HashMap::new(),
            viewer: None,
            wanted: Vec::new(),
            inflight: std::collections::HashSet::new(),
            clickable: Vec::new(),
            images_now: Vec::new(),
            images_before: Vec::new(),
        }
    }

    /// Detects the terminal's graphics support (call after entering the
    /// alternate screen, before reading input). `OUTPOST_IMAGES` overrides:
    /// `off`, `blocks`, `kitty`, `sixel`, `iterm2`, `auto`.
    pub fn detect() -> Option<Picker> {
        let choice = std::env::var("OUTPOST_IMAGES").unwrap_or_else(|_| "auto".into());
        if choice == "off" {
            return None;
        }
        if choice == "blocks" {
            return Some(Picker::halfblocks());
        }
        let mut picker = Picker::from_query_stdio().unwrap_or_else(|_| Picker::halfblocks());
        match choice.as_str() {
            "kitty" => picker.set_protocol_type(ProtocolType::Kitty),
            "sixel" => picker.set_protocol_type(ProtocolType::Sixel),
            "iterm2" => picker.set_protocol_type(ProtocolType::Iterm2),
            // No answer to the query (half-blocks): go by the terminal's name.
            _ if picker.protocol_type() == ProtocolType::Halfblocks => {
                if let Some(p) = std::env::var("TERM_PROGRAM")
                    .ok()
                    .as_deref()
                    .and_then(protocol_by_name)
                {
                    picker.set_protocol_type(p);
                }
            }
            _ => {}
        }
        Some(picker)
    }

    /// The image drawn at a terminal cell, if any.
    pub fn click_at(&self, column: u16, row: u16) -> Option<Click> {
        self.clickable
            .iter()
            .find(|(r, _)| r.contains(ratatui::layout::Position { x: column, y: row }))
            .map(|(_, c)| c.clone())
    }

    /// A picture left a place it was drawn at. Terminals keep its pixels
    /// there (ratatui only rewrites changed text), so the screen needs a
    /// full repaint.
    pub fn stale_images(&self) -> Vec<ratatui::layout::Rect> {
        self.images_before
            .iter()
            .filter(|r| !self.images_now.contains(r))
            .copied()
            .collect()
    }

    pub fn enabled(&self) -> bool {
        self.picker.is_some()
    }

    /// Attachment bytes. The demo generates its samples and reads its own
    /// uploads from disk.
    pub fn fetch(&self, a: &Attachment) -> Result<Vec<u8>> {
        if let Some(path) = a.id.strip_prefix("file:") {
            let meta = std::fs::metadata(path)?;
            if meta.len() as usize > MAX_BYTES {
                return Err(Error::Config("file larger than 25 MB".into()));
            }
            return Ok(std::fs::read(path)?);
        }
        if self.demo {
            return demo_bytes(&a.id)
                .ok_or_else(|| Error::Config(format!("no demo content for {}", a.name)));
        }
        match std::fs::read(cached_path(a)) {
            Ok(b) => Ok(b),
            Err(_) => Err(Error::Config(format!("{} is still downloading", a.name))),
        }
    }

    /// Images to download for the live UI; each is handed out once.
    pub fn take_wanted(&mut self) -> Vec<Attachment> {
        std::mem::take(&mut self.wanted)
    }

    /// A download finished: decode it on the next draw.
    pub fn ready(&mut self, id: &str) {
        self.inflight.remove(id);
        self.decoded.remove(id);
        self.thumbs.remove(id);
    }

    /// Ensures an attachment is on disk before an explicit action (save, open).
    pub fn is_local(&self, a: &Attachment) -> bool {
        self.demo || a.id.starts_with("file:") || cached_path(a).exists()
    }

    fn decoded(&mut self, a: &Attachment) -> Option<Arc<Decoded>> {
        if let Some(d) = self.decoded.get(&a.id) {
            return d.clone();
        }
        if !self.is_local(a) {
            if a.url.is_some() && self.inflight.insert(a.id.clone()) {
                self.wanted.push(a.clone());
            }
            return None;
        }
        // ponytail: decodes on the UI thread at first view; fine for chat-sized images, move to spawn_blocking for large ones.
        let d = self
            .fetch(a)
            .and_then(|b| decode(&b))
            .map(|d| {
                if a.id.starts_with("avatar-") {
                    round(d)
                } else {
                    d
                }
            })
            .map(Arc::new);
        if let Err(e) = &d {
            tracing::debug!("image {}: {e}", a.name);
        }
        let d = d.ok();
        self.decoded.insert(a.id.clone(), d.clone());
        d
    }

    /// Protocol for the inline image, sized by the widget at render time.
    /// GIFs advance to their next frame when its time has come.
    pub fn thumb(&mut self, a: &Attachment) -> Option<&mut StatefulProtocol> {
        let d = self.decoded(a)?;
        let picker = self.picker.as_ref()?;
        let now = Instant::now();
        match self.thumbs.get_mut(&a.id) {
            None => {
                let (img, delay) = d.frames.first()?.clone();
                self.thumbs.insert(
                    a.id.clone(),
                    Thumb {
                        protocol: picker.new_resize_protocol(img),
                        frame: 0,
                        next_at: now + delay.max(INLINE_FRAME_MIN),
                        drawn_at: now,
                    },
                );
            }
            Some(t) => {
                t.drawn_at = now;
                if d.animated() && now >= t.next_at {
                    t.frame = (t.frame + 1) % d.frames.len();
                    let (img, delay) = d.frames[t.frame].clone();
                    t.protocol = picker.new_resize_protocol(img);
                    t.next_at = now + delay.max(INLINE_FRAME_MIN);
                }
            }
        }
        self.thumbs.get_mut(&a.id).map(|t| &mut t.protocol)
    }

    /// Protocol for the viewer, advancing GIF frames by their delays.
    pub fn viewer_frame(&mut self, a: &Attachment, paused: bool) -> Option<&mut StatefulProtocol> {
        let d = self.decoded(a)?;
        let picker = self.picker.as_ref()?;
        let now = Instant::now();
        let fresh = self.viewer.as_ref().is_none_or(|v| v.id != a.id);
        if fresh {
            let (img, delay) = d.frames[0].clone();
            self.viewer = Some(ViewerState {
                id: a.id.clone(),
                frame: 0,
                next_at: now + delay,
                protocol: picker.new_resize_protocol(img),
            });
        } else if let Some(v) = self.viewer.as_mut()
            && d.animated()
            && !paused
            && now >= v.next_at
        {
            v.frame = (v.frame + 1) % d.frames.len();
            let (img, delay) = d.frames[v.frame].clone();
            v.next_at = now + delay;
            v.protocol = picker.new_resize_protocol(img);
        }
        self.viewer.as_mut().map(|v| &mut v.protocol)
    }

    /// When the viewer next needs a redraw for animation.
    pub fn next_frame_in(&self) -> Option<Duration> {
        let v = self.viewer.as_ref()?;
        let d = self.decoded.get(&v.id)?.as_ref()?;
        d.animated()
            .then(|| v.next_at.saturating_duration_since(Instant::now()))
    }

    /// When an inline GIF on screen next needs a redraw.
    pub fn next_inline_frame_in(&self) -> Option<Duration> {
        let now = Instant::now();
        self.thumbs
            .iter()
            .filter(|(_, t)| now.duration_since(t.drawn_at) < Duration::from_secs(1))
            .filter(|(id, _)| {
                self.decoded
                    .get(*id)
                    .and_then(|d| d.as_ref())
                    .is_some_and(|d| d.animated())
            })
            .map(|(_, t)| t.next_at.saturating_duration_since(now))
            .min()
    }

    pub fn close_viewer(&mut self) {
        self.viewer = None;
    }

    /// Saves to ~/Downloads with a timestamped, sanitised name.
    pub fn save(&self, a: &Attachment) -> Result<PathBuf> {
        let bytes = self.fetch(a)?;
        let stamp = stamp();
        let (path, mut f) = create_unique(&downloads_dir(), &a.name, &stamp)?;
        f.write_all(&bytes)?;
        Ok(path)
    }

    /// Writes to the cache and hands the file to the OS opener.
    pub fn open_external(&self, a: &Attachment) -> Result<PathBuf> {
        let path = match a.id.strip_prefix("file:") {
            Some(p) => PathBuf::from(p),
            None => {
                let dir = paths::cache_dir().join("files");
                std::fs::create_dir_all(&dir)?;
                let path = dir.join(format!(
                    "{}-{}",
                    safe_file_name(&a.id),
                    safe_file_name(&a.name)
                ));
                std::fs::write(&path, self.fetch(a)?)?;
                path
            }
        };
        if runs_when_opened(&path) {
            return Err(Error::Config(format!(
                "not opening {}: the system would run it, not show it. It is saved at {}",
                a.name,
                path.display()
            )));
        }
        let argv = outpost_core::platform::opener();
        let opener = argv[0].clone();
        Command::new(&argv[0])
            .args(&argv[1..])
            .arg(&path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| Error::Config(format!("{opener}: {e}")))?;
        Ok(path)
    }

    pub fn text(&self, a: &Attachment) -> Result<String> {
        let bytes = self.fetch(a)?;
        String::from_utf8(bytes).map_err(|_| Error::Config(format!("{} is not UTF-8 text", a.name)))
    }
}

fn stamp() -> String {
    jiff::ZonedDateTime::now()
        .strftime("%Y%m%d-%H%M%S")
        .to_string()
}

// ---- Demo content ---------------------------------------------------------

fn demo_bytes(id: &str) -> Option<Vec<u8>> {
    match id {
        "a1" => Some(png(&chart())),
        "a2" => Some(csv().into_bytes()),
        "a3" => Some(party_gif()),
        _ => None,
    }
}

fn png(img: &RgbaImage) -> Vec<u8> {
    let mut out = Cursor::new(Vec::new());
    DynamicImage::ImageRgba8(img.clone())
        .write_to(&mut out, ImageFormat::Png)
        .expect("PNG encodes");
    out.into_inner()
}

fn fill(img: &mut RgbaImage, x0: u32, y0: u32, x1: u32, y1: u32, c: [u8; 4]) {
    for y in y0..y1.min(img.height()) {
        for x in x0..x1.min(img.width()) {
            img.put_pixel(x, y, Rgba(c));
        }
    }
}

/// Before/after bar chart of reconnects per hour.
fn chart() -> RgbaImage {
    let (w, h) = (480, 270);
    let mut img = RgbaImage::from_pixel(w, h, Rgba([24, 26, 33, 255]));
    for y in (40..h - 30).step_by(40) {
        fill(&mut img, 30, y, w - 20, y + 1, [60, 64, 76, 255]);
    }
    let before = [1180, 1240, 1210, 1260, 1190, 1230];
    let after = [120, 95, 88, 92, 85, 90];
    let scale = |v: u32| (v * (h - 70)) / 1300;
    for (i, (b, a)) in before.iter().zip(after).enumerate() {
        let x = 40 + i as u32 * 72;
        fill(
            &mut img,
            x,
            h - 30 - scale(*b),
            x + 26,
            h - 30,
            [229, 83, 75, 255],
        );
        fill(
            &mut img,
            x + 30,
            h - 30 - scale(a),
            x + 56,
            h - 30,
            [86, 196, 120, 255],
        );
    }
    fill(&mut img, 30, h - 30, w - 20, h - 28, [140, 144, 156, 255]);
    img
}

fn csv() -> String {
    let mut s = String::from("hour,reconnects_before,reconnects_after\n");
    for h in 0..24 {
        s.push_str(&format!(
            "{h:02}:00,{},{}\n",
            1150 + (h * 37) % 120,
            80 + (h * 13) % 25
        ));
    }
    s
}

/// Small looping confetti animation.
fn party_gif() -> Vec<u8> {
    let (w, h) = (160u32, 100u32);
    let colors = [
        [255, 99, 132, 255],
        [255, 205, 86, 255],
        [75, 192, 192, 255],
        [54, 162, 235, 255],
        [153, 102, 255, 255],
    ];
    let mut frames = Vec::new();
    for f in 0..16u32 {
        let mut img = RgbaImage::from_pixel(w, h, Rgba([20, 24, 38, 255]));
        for i in 0..30u32 {
            let x = (i * 53 + f * (3 + i % 4)) % w;
            let y = (i * 29 + f * (5 + i % 3)) % h;
            fill(&mut img, x, y, x + 5, y + 5, colors[(i % 5) as usize]);
        }
        frames.push(Frame::from_parts(
            img,
            0,
            0,
            image::Delay::from_numer_denom_ms(90, 1),
        ));
    }
    let mut out = Vec::new();
    {
        let mut enc = GifEncoder::new_with_speed(&mut out, 20);
        enc.set_repeat(Repeat::Infinite).expect("repeat");
        enc.encode_frames(frames).expect("GIF encodes");
    }
    out
}

#[cfg(test)]
mod tests {

    #[test]
    fn a_picture_that_moves_asks_for_a_repaint() {
        use ratatui::layout::Rect;
        let mut m = Media::new(None, true);
        let at = |y| Rect {
            x: 3,
            y,
            width: 30,
            height: 8,
        };
        m.images_before = vec![at(10)];
        m.images_now = vec![at(10)];
        assert!(m.stale_images().is_empty(), "same place: nothing to clean");
        m.images_now = vec![at(7)];
        assert!(
            !m.stale_images().is_empty(),
            "scrolled: the old place keeps pixels"
        );
        m.images_before = vec![];
        assert!(
            m.stale_images().is_empty(),
            "a new picture leaves nothing behind"
        );
    }

    #[test]
    fn avatars_are_round() {
        let img = DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
            40,
            30,
            image::Rgba([10, 200, 10, 255]),
        ));
        let d = round(Decoded {
            frames: vec![(img, Duration::ZERO)],
        });
        let out = d.frames[0].0.to_rgba8();
        assert_eq!(out.dimensions(), (30, 30), "the centre square");
        assert_eq!(out.get_pixel(0, 0)[3], 0, "corners are transparent");
        assert_eq!(out.get_pixel(15, 15)[3], 255, "the middle stays");
        assert!(
            out.get_pixel(15, 0)[3] > 0,
            "the edge of the circle touches the side"
        );
    }

    #[test]
    fn avatars_become_png_for_notifiers() {
        let dir = std::env::temp_dir().join(format!("outpost-png-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("avatar-u1-file");
        image::RgbImage::from_pixel(4, 4, image::Rgb([200, 30, 30]))
            .save_with_format(&src, image::ImageFormat::WebP)
            .unwrap();
        let png = as_png(&src).expect("converted");
        assert!(png.to_string_lossy().ends_with(".round.png"));
        assert_eq!(
            image::ImageReader::open(&png)
                .unwrap()
                .with_guessed_format()
                .unwrap()
                .format(),
            Some(image::ImageFormat::Png)
        );
        std::fs::remove_dir_all(dir).ok();
    }

    use super::*;

    #[test]
    fn decodes_demo_png_and_animated_gif() {
        let png = decode(&demo_bytes("a1").unwrap()).unwrap();
        assert!(!png.animated());
        assert_eq!(png.frames[0].0.width(), 480);
        let gif = decode(&demo_bytes("a3").unwrap()).unwrap();
        assert_eq!(gif.frames.len(), 16);
        assert!(gif.frames.iter().all(|(_, d)| *d >= MIN_FRAME));
    }

    #[test]
    fn rejects_garbage_huge_and_unsupported() {
        assert!(decode(b"not an image").is_err());
        assert!(decode(&vec![0u8; MAX_BYTES + 1]).is_err());
        // A PNG header claiming 100000 x 100000 pixels is refused before allocating.
        let mut bomb = png(&RgbaImage::new(1, 1));
        bomb[16..20].copy_from_slice(&100_000u32.to_be_bytes());
        bomb[20..24].copy_from_slice(&100_000u32.to_be_bytes());
        assert!(decode(&bomb).is_err());
        let mut bmp = Cursor::new(Vec::new());
        DynamicImage::ImageRgba8(RgbaImage::new(2, 2))
            .write_to(&mut bmp, ImageFormat::Bmp)
            .ok();
        if !bmp.get_ref().is_empty() {
            assert!(decode(bmp.get_ref()).is_err());
        }
    }

    #[test]
    fn file_names_are_sanitised_and_never_overwritten() {
        assert_eq!(safe_file_name("../../etc/passwd"), "_.._etc_passwd");
        assert_eq!(safe_file_name(".bashrc"), "bashrc");
        assert_eq!(safe_file_name("a\x1b[31mb.txt"), "a_[31mb.txt");
        assert_eq!(safe_file_name("   "), "attachment");
        assert!(safe_file_name(&"x".repeat(300)).chars().count() <= 100);

        let dir = tempfile_dir();
        let (p1, _) = create_unique(&dir, "report.pdf", "20261209-101500").unwrap();
        let (p2, _) = create_unique(&dir, "report.pdf", "20261209-101500").unwrap();
        assert_eq!(p1.file_name().unwrap(), "report-20261209-101500.pdf");
        assert_eq!(p2.file_name().unwrap(), "report-20261209-101500-2.pdf");
        let _ = std::fs::remove_dir_all(dir);
    }

    fn tempfile_dir() -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "outpost-media-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::create_dir_all(&d).unwrap();
        d
    }
}

#[cfg(test)]
mod open_tests {
    #[test]
    fn executables_are_not_opened() {
        for f in [
            "setup.EXE",
            "run.cmd",
            "x.ps1",
            "Tool.app",
            "go.command",
            "a.sh",
        ] {
            assert!(super::runs_when_opened(std::path::Path::new(f)), "{f}");
        }
        for f in ["report.pdf", "photo.png", "notes.txt", "noext"] {
            assert!(!super::runs_when_opened(std::path::Path::new(f)), "{f}");
        }
    }
}

#[cfg(test)]
mod protocol_tests {
    use super::*;

    #[test]
    fn inline_gifs_play_and_still_images_do_not() {
        let mut m = Media::new(Some(Picker::halfblocks()), true);
        let gif = Attachment {
            id: "a3".into(),
            name: "party.gif".into(),
            size: 0,
            mime: "image/gif".into(),
            url: None,
        };
        assert!(m.thumb(&gif).is_some());
        assert_eq!(m.thumbs["a3"].frame, 0);
        // On screen and due: the next frame.
        std::thread::sleep(INLINE_FRAME_MIN + Duration::from_millis(20));
        assert!(m.next_inline_frame_in().is_some());
        m.thumb(&gif);
        assert_eq!(m.thumbs["a3"].frame, 1);
        let png = Attachment {
            id: "a1".into(),
            name: "x.png".into(),
            size: 0,
            mime: "image/png".into(),
            url: None,
        };
        m.thumb(&png);
        std::thread::sleep(INLINE_FRAME_MIN + Duration::from_millis(20));
        m.thumb(&png);
        assert_eq!(m.thumbs["a1"].frame, 0);
    }

    #[test]
    fn terminals_that_do_not_answer_are_known_by_name() {
        assert_eq!(protocol_by_name("WarpTerminal"), Some(ProtocolType::Iterm2));
        assert_eq!(protocol_by_name("iTerm.app"), Some(ProtocolType::Iterm2));
        assert_eq!(protocol_by_name("ghostty"), Some(ProtocolType::Kitty));
        assert_eq!(protocol_by_name("Apple_Terminal"), None);
    }
}

#[cfg(test)]
mod host_tests {
    #[test]
    fn session_only_goes_to_inbox_itself() {
        assert_eq!(
            super::host_of("https://API.inbox.example/v1?x").as_deref(),
            Some("api.inbox.example")
        );
        assert_eq!(
            super::host_of("https://u:p@static.klipy.com:443/a.gif").as_deref(),
            Some("static.klipy.com")
        );
        assert!(super::host_of("api.inbox.example/x").is_none());
        assert_ne!(
            super::host_of("https://static.klipy.com/a.gif"),
            super::host_of("https://api.inbox.example")
        );
    }
}
