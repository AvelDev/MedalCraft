//! The work of the graphics card: adds pictures up and gives the result to the main memory in
//! the colours of the recording.
use ::windows::{
    Win32::Graphics::{
        Direct3D::{
            D3D_DRIVER_TYPE, D3D_FEATURE_LEVEL_11_0, D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST,
            Fxc::D3DCompile, ID3DBlob, ID3DInclude,
        },
        Direct3D11::*,
        Dxgi::{Common::*, DXGI_ERROR_WAS_STILL_DRAWING, IDXGIDevice},
    },
    core::{Interface, PCSTR, s},
};
use medalcraft_core::{Error, Result, video::PixelFormat};
use std::{collections::VecDeque, mem::size_of};

const SHADERS: &str = include_str!("studio.hlsl");
/// Results that the graphics card may still be working on.
const WAITING: usize = 4;

pub(super) fn failed(what: &str) -> impl Fn(::windows::core::Error) -> Error + '_ {
    move |e| Error::backend(format!("{what}: {e}"))
}

/// The same as `cbuffer About` in the shaders.
#[repr(C)]
struct About {
    source: [f32; 4],
    weight: f32,
    white: f32,
    is_linear: f32,
    is_hdr: f32,
}

#[derive(Clone)]
pub struct Card {
    pub device: ID3D11Device,
    pub context: ID3D11DeviceContext,
}

impl Card {
    pub fn new(driver: D3D_DRIVER_TYPE) -> Result<Self> {
        let (mut device, mut context) = (None, None);
        // SAFETY: the pointers are to live variables that take the interfaces over.
        unsafe {
            D3D11CreateDevice(
                None,
                driver,
                Default::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                Some(&[D3D_FEATURE_LEVEL_11_0]),
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )
        }
        .map_err(failed("graphics card"))?;
        let none = || Error::backend("no graphics card");
        let card = Self {
            device: device.ok_or_else(none)?,
            context: context.ok_or_else(none)?,
        };
        // SAFETY: calls without pointers on live interfaces.
        unsafe {
            // Windows uses the device from its own threads for the pictures.
            if let Ok(many) = card.context.cast::<ID3D11Multithread>() {
                let _ = many.SetMultithreadProtected(true);
            }
            // A game that keeps the card busy must not stop the recording.
            if let Ok(dxgi) = card.device.cast::<IDXGIDevice>() {
                let _ = dxgi.SetGPUThreadPriority(7);
            }
        }
        Ok(card)
    }

    /// Without a way to bind it, it is one that the processor reads.
    pub fn texture(
        &self,
        (width, height): (u32, u32),
        format: DXGI_FORMAT,
        bind: D3D11_BIND_FLAG,
        data: Option<&[u8]>,
    ) -> Result<ID3D11Texture2D> {
        let read = bind.0 == 0;
        let about = D3D11_TEXTURE2D_DESC {
            Width: width,
            Height: height,
            MipLevels: 1,
            ArraySize: 1,
            Format: format,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: if read {
                D3D11_USAGE_STAGING
            } else {
                D3D11_USAGE_DEFAULT
            },
            BindFlags: bind.0 as u32,
            CPUAccessFlags: if read {
                D3D11_CPU_ACCESS_READ.0 as u32
            } else {
                0
            },
            MiscFlags: 0,
        };
        let first = data.map(|d| D3D11_SUBRESOURCE_DATA {
            pSysMem: d.as_ptr().cast(),
            SysMemPitch: d.len() as u32 / height,
            SysMemSlicePitch: 0,
        });
        let mut made = None;
        // SAFETY: `first` describes `data`, which has whole rows and is read only in the call.
        unsafe {
            let first = first.as_ref().map(std::ptr::from_ref);
            self.device.CreateTexture2D(&about, first, Some(&mut made))
        }
        .map_err(failed("texture"))?;
        made.ok_or_else(|| Error::backend("no texture"))
    }

    fn view(&self, texture: &ID3D11Texture2D) -> Result<ID3D11ShaderResourceView> {
        let mut view = None;
        // SAFETY: the texture is live and the pointer is to a live variable.
        unsafe {
            self.device
                .CreateShaderResourceView(texture, None, Some(&mut view))
        }
        .map_err(failed("view"))?;
        view.ok_or_else(|| Error::backend("no view"))
    }

    fn target(&self, texture: &ID3D11Texture2D) -> Result<ID3D11RenderTargetView> {
        let mut view = None;
        // SAFETY: as above.
        unsafe {
            self.device
                .CreateRenderTargetView(texture, None, Some(&mut view))
        }
        .map_err(failed("target"))?;
        view.ok_or_else(|| Error::backend("no target"))
    }
}

fn compile(entry: PCSTR, model: PCSTR) -> Result<Vec<u8>> {
    let (mut code, mut errors): (Option<ID3DBlob>, Option<ID3DBlob>) = (None, None);
    // SAFETY: the source and the names are live, and the blobs are read while they are held.
    unsafe {
        let done = D3DCompile(
            SHADERS.as_ptr().cast(),
            SHADERS.len(),
            s!("studio"),
            None,
            None::<&ID3DInclude>,
            entry,
            model,
            0,
            0,
            &mut code,
            Some(&mut errors),
        );
        let bytes = |b: &ID3DBlob| {
            let start = b.GetBufferPointer().cast::<u8>();
            std::slice::from_raw_parts(start, b.GetBufferSize()).to_vec()
        };
        match (done, code) {
            (Ok(()), Some(code)) => Ok(bytes(&code)),
            _ => {
                let why = errors.as_ref().map(bytes).unwrap_or_default();
                let why = String::from_utf8_lossy(&why).into_owned();
                Err(Error::backend(format!("shader: {why}")))
            }
        }
    }
}

/// A plane of the result, and what brings it to the main memory.
struct Plane {
    size: (u32, u32),
    /// Bytes of a pixel.
    depth: usize,
    texture: ID3D11Texture2D,
    target: ID3D11RenderTargetView,
    shader: ID3D11PixelShader,
    copies: Vec<ID3D11Texture2D>,
}

/// Left, top, width and height in pixels.
pub type Part = (u32, u32, u32, u32);

/// The picture that is seen now.
struct Shown {
    texture: ID3D11Texture2D,
    view: ID3D11ShaderResourceView,
    size: (u32, u32),
    format: DXGI_FORMAT,
    part: Part,
}

pub struct Mixer {
    card: Card,
    size: (u32, u32),
    /// What makes the white of SDR 1.0.
    white: f32,
    hdr: bool,
    sum: (ID3D11RenderTargetView, ID3D11ShaderResourceView),
    planes: Vec<Plane>,
    corners: ID3D11VertexShader,
    add: ID3D11PixelShader,
    smooth: ID3D11SamplerState,
    adding: ID3D11BlendState,
    about: ID3D11Buffer,
    shown: Option<Shown>,
    /// Places in `Plane::copies` that wait for the card, the oldest first.
    waiting: VecDeque<usize>,
    next: usize,
}

impl Mixer {
    /// `white`: nits of the white of SDR on a monitor in HDR.
    pub fn new(card: Card, size: (u32, u32), output: PixelFormat, white: f32) -> Result<Self> {
        let pixel = |entry| -> Result<ID3D11PixelShader> {
            let code = compile(entry, s!("ps_5_0"))?;
            let mut shader = None;
            // SAFETY: the code is live during the call.
            unsafe {
                card.device
                    .CreatePixelShader(&code, None, Some(&mut shader))
            }
            .map_err(failed("shader"))?;
            shader.ok_or_else(|| Error::backend("no shader"))
        };
        let half = (size.0 / 2, size.1 / 2);
        let wanted = match output {
            PixelFormat::Nv12 => vec![
                (size, 1, DXGI_FORMAT_R8_UNORM, s!("light")),
                (half, 2, DXGI_FORMAT_R8G8_UNORM, s!("chroma")),
            ],
            PixelFormat::P010 => vec![
                (size, 2, DXGI_FORMAT_R16_UNORM, s!("light")),
                (half, 4, DXGI_FORMAT_R16G16_UNORM, s!("chroma")),
            ],
            PixelFormat::Bgrx => vec![(size, 4, DXGI_FORMAT_B8G8R8A8_UNORM, s!("colours"))],
            PixelFormat::Rgbx => vec![(size, 4, DXGI_FORMAT_R8G8B8A8_UNORM, s!("colours"))],
        };
        let mut planes = Vec::new();
        for (size, depth, format, entry) in wanted {
            let texture = card.texture(size, format, D3D11_BIND_RENDER_TARGET, None)?;
            let copy = |_| card.texture(size, format, D3D11_BIND_FLAG(0), None);
            planes.push(Plane {
                size,
                depth,
                target: card.target(&texture)?,
                texture,
                shader: pixel(entry)?,
                copies: (0..WAITING).map(copy).collect::<Result<_>>()?,
            });
        }
        let both = D3D11_BIND_FLAG(D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0);
        let sum = card.texture(size, DXGI_FORMAT_R16G16B16A16_FLOAT, both, None)?;
        let sum = (card.target(&sum)?, card.view(&sum)?);
        let code = compile(s!("whole"), s!("vs_5_0"))?;
        let (mut corners, mut smooth, mut adding, mut about) = (None, None, None, None);
        let sampler = D3D11_SAMPLER_DESC {
            Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
            AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
            AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
            AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
            MaxAnisotropy: 1,
            ComparisonFunc: D3D11_COMPARISON_NEVER,
            MaxLOD: f32::MAX,
            ..Default::default()
        };
        let mut blend = D3D11_BLEND_DESC::default();
        blend.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC {
            BlendEnable: true.into(),
            SrcBlend: D3D11_BLEND_ONE,
            DestBlend: D3D11_BLEND_ONE,
            BlendOp: D3D11_BLEND_OP_ADD,
            SrcBlendAlpha: D3D11_BLEND_ONE,
            DestBlendAlpha: D3D11_BLEND_ONE,
            BlendOpAlpha: D3D11_BLEND_OP_ADD,
            RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8,
        };
        let buffer = D3D11_BUFFER_DESC {
            ByteWidth: size_of::<About>() as u32,
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
            ..Default::default()
        };
        // SAFETY: the descriptions and the results are live variables.
        unsafe {
            let d = &card.device;
            d.CreateVertexShader(&code, None, Some(&mut corners))
                .and_then(|()| d.CreateSamplerState(&sampler, Some(&mut smooth)))
                .and_then(|()| d.CreateBlendState(&blend, Some(&mut adding)))
                .and_then(|()| d.CreateBuffer(&buffer, None, Some(&mut about)))
        }
        .map_err(failed("graphics card"))?;
        let (Some(corners), Some(smooth), Some(adding), Some(about)) =
            (corners, smooth, adding, about)
        else {
            return Err(Error::backend("the graphics card has no place"));
        };
        let add = pixel(s!("add"))?;
        let mixer = Self {
            card,
            size,
            white: 80.0 / white.max(1.0),
            hdr: output == PixelFormat::P010,
            sum,
            planes,
            corners,
            add,
            smooth,
            adding,
            about,
            shown: None,
            waiting: VecDeque::new(),
            next: 0,
        };
        mixer.clear();
        Ok(mixer)
    }

    fn clear(&self) {
        let context = &self.card.context;
        // SAFETY: the target is live.
        unsafe { context.ClearRenderTargetView(&self.sum.0, &[0.0; 4]) };
    }

    /// Another picture is seen from now on.
    pub fn show(&mut self, picture: &ID3D11Texture2D, part: Part) -> Result<()> {
        let mut about = D3D11_TEXTURE2D_DESC::default();
        // SAFETY: the texture is live and the pointer is to a live variable.
        unsafe { picture.GetDesc(&mut about) };
        let (size, format) = ((about.Width, about.Height), about.Format);
        let fits = |s: &Shown| (s.size, s.format) == (size, format);
        if !self.shown.as_ref().is_some_and(fits) {
            let bind = D3D11_BIND_SHADER_RESOURCE;
            let texture = self.card.texture(size, format, bind, None)?;
            self.shown = Some(Shown {
                view: self.card.view(&texture)?,
                texture,
                size,
                format,
                part,
            });
        }
        if let Some(shown) = &mut self.shown {
            shown.part = part;
            // SAFETY: both have the same size and format. The copy lets Windows have its own
            // picture back.
            unsafe { self.card.context.CopyResource(&shown.texture, picture) };
        }
        Ok(())
    }

    fn draw(
        &self,
        to: &ID3D11RenderTargetView,
        place: [f32; 4],
        from: &ID3D11ShaderResourceView,
        shader: &ID3D11PixelShader,
        blend: Option<&ID3D11BlendState>,
        about: &About,
    ) {
        let [left, top, width, height] = place;
        let viewport = D3D11_VIEWPORT {
            TopLeftX: left,
            TopLeftY: top,
            Width: width,
            Height: height,
            MinDepth: 0.0,
            MaxDepth: 1.0,
        };
        let context = &self.card.context;
        // SAFETY: every interface is live, `about` has the size of the buffer, and the views
        // are let go at the end, so none is read and written at once.
        unsafe {
            let data = std::ptr::from_ref(about).cast();
            context.UpdateSubresource(&self.about, 0, None, data, 0, 0);
            context.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            context.VSSetShader(&self.corners, None);
            context.PSSetShader(shader, None);
            context.VSSetConstantBuffers(0, Some(&[Some(self.about.clone())]));
            context.PSSetConstantBuffers(0, Some(&[Some(self.about.clone())]));
            context.PSSetSamplers(0, Some(&[Some(self.smooth.clone())]));
            context.RSSetViewports(Some(&[viewport]));
            context.OMSetBlendState(blend, None, u32::MAX);
            context.OMSetRenderTargets(Some(&[Some(to.clone())]), None);
            context.PSSetShaderResources(0, Some(&[Some(from.clone())]));
            context.Draw(3, 0);
            context.PSSetShaderResources(0, Some(&[None]));
            context.OMSetRenderTargets(None, None);
        }
    }

    fn about(&self, source: [f32; 4], weight: f32) -> About {
        let shown = self.shown.as_ref();
        let linear = shown.is_some_and(|s| s.format == DXGI_FORMAT_R16G16B16A16_FLOAT);
        About {
            source,
            weight,
            white: self.white,
            is_linear: f32::from(u8::from(linear)),
            is_hdr: f32::from(u8::from(self.hdr)),
        }
    }

    /// Adds the picture that is seen to the sum.
    pub fn add(&self, weight: f32) {
        let Some(shown) = &self.shown else { return };
        let (w, h) = (shown.size.0 as f32, shown.size.1 as f32);
        let (left, top) = (shown.part.0 as f32, shown.part.1 as f32);
        let (width, height) = (shown.part.2.max(1) as f32, shown.part.3.max(1) as f32);
        // A window may change its shape; the recording keeps its own.
        let all = (self.size.0 as f32, self.size.1 as f32);
        let scale = (all.0 / width).min(all.1 / height);
        let snug = |full: f32, side: f32| {
            let size = (side * scale).round();
            // Not a line of black because of a pixel of rounding.
            if full - size < 2.0 { full } else { size }
        };
        let (pw, ph) = (snug(all.0, width), snug(all.1, height));
        let middle = |full: f32, side: f32| ((full - side) / 2.0).floor();
        let place = [middle(all.0, pw), middle(all.1, ph), pw, ph];
        let about = self.about([left / w, top / h, width / w, height / h], weight);
        let blend = Some(&self.adding);
        self.draw(&self.sum.0, place, &shown.view, &self.add, blend, &about);
    }

    /// Ends the picture. With `wanted` it goes to the main memory, see `take`.
    pub fn done(&mut self, wanted: bool) {
        // The card is too far behind when no place is left: this one is lost.
        if wanted && self.waiting.len() < WAITING {
            let about = self.about([0.0, 0.0, 1.0, 1.0], 1.0);
            for plane in &self.planes {
                let place = [0.0, 0.0, plane.size.0 as f32, plane.size.1 as f32];
                let from = &self.sum.1;
                self.draw(&plane.target, place, from, &plane.shader, None, &about);
                let copy = &plane.copies[self.next];
                // SAFETY: both have the same size and format.
                unsafe { self.card.context.CopyResource(copy, &plane.texture) };
            }
            // SAFETY: no pointers.
            unsafe { self.card.context.Flush() };
            self.waiting.push_back(self.next);
            self.next = (self.next + 1) % WAITING;
        }
        self.clear();
    }

    pub fn is_waiting(&self) -> bool {
        !self.waiting.is_empty()
    }

    /// Bytes of a finished picture.
    pub fn bytes(&self) -> usize {
        let size = |p: &Plane| p.size.0 as usize * p.size.1 as usize * p.depth;
        self.planes.iter().map(size).sum()
    }

    /// The oldest finished picture; false when the card is still working on it.
    pub fn take(&mut self, to: &mut [u8]) -> Result<bool> {
        let Some(place) = self.waiting.front().copied() else {
            return Ok(false);
        };
        let context = &self.card.context;
        let mut rest = to;
        for plane in &self.planes {
            let copy = &plane.copies[place];
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            let flags = D3D11_MAP_FLAG_DO_NOT_WAIT.0 as u32;
            // SAFETY: a texture for reading and a pointer to a live variable.
            let ready = unsafe { context.Map(copy, 0, D3D11_MAP_READ, flags, Some(&mut mapped)) };
            match ready {
                Err(e) if e.code() == DXGI_ERROR_WAS_STILL_DRAWING => return Ok(false),
                other => other.map_err(failed("a picture from the graphics card"))?,
            }
            let (row, rows) = (plane.size.0 as usize * plane.depth, plane.size.1 as usize);
            let (own, others) = rest.split_at_mut(row * rows);
            for (y, line) in own.chunks_exact_mut(row).enumerate() {
                // SAFETY: the mapped texture has that many rows, `RowPitch` apart, and each is
                // at least `row` bytes long.
                unsafe {
                    let from = mapped.pData.cast::<u8>().add(y * mapped.RowPitch as usize);
                    std::ptr::copy_nonoverlapping(from, line.as_mut_ptr(), row);
                }
            }
            // SAFETY: it was mapped above.
            unsafe { context.Unmap(copy, 0) };
            rest = others;
        }
        self.waiting.pop_front();
        Ok(true)
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use ::windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_WARP;
    use std::time::Duration;

    /// Without the graphics card, so a game has it for itself.
    fn card() -> Card {
        Card::new(D3D_DRIVER_TYPE_WARP).unwrap()
    }

    pub fn plain(card: &Card, size: (u32, u32), bgra: [u8; 4]) -> ID3D11Texture2D {
        let data = bgra.repeat((size.0 * size.1) as usize);
        let format = DXGI_FORMAT_B8G8R8A8_UNORM;
        let bind = D3D11_BIND_SHADER_RESOURCE;
        card.texture(size, format, bind, Some(&data)).unwrap()
    }

    /// Of a monitor in HDR: 1.0 is 80 nits.
    fn bright(card: &Card, nits: [f32; 3]) -> ID3D11Texture2D {
        let half = |v: f32| {
            let bits = v.to_bits();
            let exponent = (bits >> 23 & 0xFF) as i32 - 127 + 15;
            match v {
                0.0 => 0,
                _ => ((exponent as u32) << 10 | bits >> 13 & 0x3FF) as u16,
            }
        };
        let numbers = nits.map(|n| n / 80.0).into_iter().chain([1.0]);
        let pixel: Vec<u8> = numbers.flat_map(|v| half(v).to_le_bytes()).collect();
        let format = DXGI_FORMAT_R16G16B16A16_FLOAT;
        let bind = D3D11_BIND_SHADER_RESOURCE;
        card.texture((64, 64), format, bind, Some(&pixel.repeat(64 * 64)))
            .unwrap()
    }

    fn finished(m: &mut Mixer) -> Vec<u8> {
        m.done(true);
        let mut data = vec![0; m.bytes()];
        for _ in 0..1000 {
            if m.take(&mut data).unwrap() {
                return data;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        panic!("no picture");
    }

    const ALL: Part = (0, 0, 64, 64);

    #[test]
    fn colours_are_those_of_a_recording() {
        let card = card();
        let mut m = Mixer::new(card.clone(), (64, 64), PixelFormat::Nv12, 80.0).unwrap();
        // BT.709 in the limited range.
        for (bgra, yuv) in [
            ([255, 255, 255, 0], [235, 128, 128]),
            ([0, 0, 0, 0], [16, 128, 128]),
            ([0, 0, 255, 0], [63, 102, 240]),
            ([255, 0, 0, 0], [32, 240, 118]),
            ([128, 128, 128, 0], [126, 128, 128]),
        ] {
            m.show(&plain(&card, (64, 64), bgra), ALL).unwrap();
            m.add(1.0);
            let data = finished(&mut m);
            let got = [data[64 * 30 + 9], data[64 * 64 + 100], data[64 * 64 + 101]];
            for (a, b) in got.into_iter().zip(yuv) {
                assert!(a.abs_diff(b) <= 1, "{bgra:?}: {got:?}, not {yuv:?}");
            }
        }
    }

    #[test]
    fn light_is_mixed_and_not_numbers() {
        let card = card();
        let mut m = Mixer::new(card.clone(), (64, 64), PixelFormat::Bgrx, 80.0).unwrap();
        let black = plain(&card, (64, 64), [0; 4]);
        let white = plain(&card, (64, 64), [255; 4]);
        m.show(&white, ALL).unwrap();
        m.add(0.5);
        m.show(&black, ALL).unwrap();
        m.add(0.5);
        // Half of the light is 188 in sRGB.
        let got = finished(&mut m)[4000];
        assert!(got.abs_diff(188) <= 1, "{got}");
        // The sum starts again.
        m.add(1.0);
        assert_eq!(finished(&mut m)[4000], 0);
        // A quarter of the time was not seen by anybody: it does not make it darker.
        m.show(&white, ALL).unwrap();
        m.add(0.75);
        assert_eq!(finished(&mut m)[4000], 255);
    }

    #[test]
    fn a_window_of_another_shape_stays_in_the_middle() {
        let card = card();
        let mut m = Mixer::new(card.clone(), (64, 64), PixelFormat::Bgrx, 80.0).unwrap();
        // Only the right half of the picture is white and wanted.
        let mut data = vec![0u8; 128 * 32 * 4];
        for (i, pixel) in data.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            pixel.fill(if i % 128 >= 64 { 255 } else { 90 });
        }
        let format = DXGI_FORMAT_B8G8R8A8_UNORM;
        let bind = D3D11_BIND_SHADER_RESOURCE;
        let wide = card.texture((128, 32), format, bind, Some(&data)).unwrap();
        m.show(&wide, (66, 0, 62, 32)).unwrap();
        m.add(1.0);
        let data = finished(&mut m);
        let at = |x: usize, y: usize| data[(y * 64 + x) * 4];
        assert_eq!((at(32, 2), at(32, 32), at(32, 61)), (0, 255, 0));
        assert_eq!((at(1, 32), at(62, 32)), (255, 255));
    }

    #[test]
    fn hdr_gets_the_colours_of_other_screens() {
        let card = card();
        let mut m = Mixer::new(card.clone(), (64, 64), PixelFormat::Bgrx, 160.0).unwrap();
        let mut grey = |nits: f32| {
            m.show(&bright(&card, [nits; 3]), ALL).unwrap();
            m.add(1.0);
            finished(&mut m)[4000]
        };
        // Half of the white of SDR is as it was, and brighter light has somewhere to go.
        assert!(grey(80.0).abs_diff(188) <= 1);
        let (white, sun) = (grey(160.0), grey(1280.0));
        assert!((248..=253).contains(&white) && sun > white, "{white} {sun}");
        // A bright red stays red.
        m.show(&bright(&card, [1280.0, 0.0, 0.0]), ALL).unwrap();
        m.add(1.0);
        let data = finished(&mut m);
        assert!(data[4002] > 250 && data[4001] < 3 && data[4000] < 3);
    }

    #[test]
    fn hdr10_has_ten_bits_and_the_curve_of_pq() {
        let card = card();
        let mut m = Mixer::new(card.clone(), (64, 64), PixelFormat::P010, 200.0).unwrap();
        for nits in [0.0f32, 80.0, 1280.0] {
            m.show(&bright(&card, [nits; 3]), ALL).unwrap();
            m.add(1.0);
            let data = finished(&mut m);
            assert_eq!(data.len(), 64 * 64 * 3);
            let at = |i: usize| u16::from_le_bytes([data[i], data[i + 1]]) >> 6;
            let l = f64::from(nits / 10000.0).powf(0.159_301_757_812_5);
            let pq = ((0.835_937_5 + 18.851_562_5 * l) / (1.0 + 18.6875 * l)).powf(78.84375);
            let exact = (64.0 + 876.0 * pq).round() as u16;
            assert!(at(4000).abs_diff(exact) <= 1, "{nits}: {}", at(4000));
            assert!(at(64 * 64 * 2 + 400).abs_diff(512) <= 1);
        }
    }
}
