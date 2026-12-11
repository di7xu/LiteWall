use crate::config::{Config, ScalingMode};
use std::path::Path;
use windows::core::{Interface, Result, BOOL, BSTR, HRESULT};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_HARDWARE, D3D_FEATURE_LEVEL_10_0, D3D_FEATURE_LEVEL_10_1,
    D3D_FEATURE_LEVEL_11_0,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, D3D11_CREATE_DEVICE_BGRA_SUPPORT,
    D3D11_CREATE_DEVICE_VIDEO_SUPPORT, D3D11_SDK_VERSION,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_IGNORE, DXGI_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    IDXGIDevice, IDXGIFactory2, IDXGISwapChain1, DXGI_PRESENT, DXGI_SCALING_STRETCH,
    DXGI_SWAP_EFFECT_FLIP_DISCARD, DXGI_USAGE_RENDER_TARGET_OUTPUT,
};
use windows::Win32::Media::MediaFoundation::{
    IMFAttributes, IMFDXGIDeviceManager, IMFMediaEngine, IMFMediaEngineClassFactory,
    IMFMediaEngineEx, MFCreateAttributes, MFCreateDXGIDeviceManager, MFMediaType_Audio,
    MFVideoNormalizedRect, MFARGB, MF_MEDIA_ENGINE_DXGI_MANAGER,
    MF_MEDIA_ENGINE_VIDEO_OUTPUT_FORMAT, MF_MT_MAJOR_TYPE,
};
use windows::Win32::System::Com::StructuredStorage::PropVariantClear;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::System::Variant::VT_CLSID;
use windows::Win32::UI::WindowsAndMessaging::{GetClientRect, KillTimer, SetTimer};

const FRAME_TIMER_ID: usize = 1;
const FRAME_INTERVAL_MS: u32 = 33;

pub struct MediaEnginePlayer {
    window: HWND,
    device: Option<ID3D11Device>,
    context: Option<ID3D11DeviceContext>,
    device_manager: Option<IMFDXGIDeviceManager>,
    engine: Option<IMFMediaEngine>,
    engine_ex: Option<IMFMediaEngineEx>,
    swap_chain: Option<IDXGISwapChain1>,
    audio_streams: Vec<u32>,
    scaling: ScalingMode,
    muted: bool,
    volume: f64,
    paused: bool,
    metadata_ready: bool,
    last_frame_time: Option<i64>,
}

impl MediaEnginePlayer {
    pub fn new(window: HWND, config: &Config) -> Result<Self> {
        let mut player = Self {
            window,
            device: None,
            context: None,
            device_manager: None,
            engine: None,
            engine_ex: None,
            swap_chain: None,
            audio_streams: Vec::new(),
            scaling: config.scaling,
            muted: config.muted,
            volume: config.volume,
            paused: false,
            metadata_ready: false,
            last_frame_time: None,
        };
        player.initialize()?;
        Ok(player)
    }

    fn initialize(&mut self) -> Result<()> {
        let feature_levels = [
            D3D_FEATURE_LEVEL_11_0,
            D3D_FEATURE_LEVEL_10_1,
            D3D_FEATURE_LEVEL_10_0,
        ];
        let mut device = None;
        let mut context = None;
        let mut selected_feature_level = D3D_FEATURE_LEVEL_11_0;
        unsafe {
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                Default::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
                Some(&feature_levels),
                D3D11_SDK_VERSION,
                Some(&mut device),
                Some(&mut selected_feature_level),
                Some(&mut context),
            )?;
        }
        self.device = device;
        self.context = context;

        let mut reset_token = 0;
        let mut device_manager = None;
        unsafe {
            MFCreateDXGIDeviceManager(&mut reset_token, &mut device_manager)?;
            device_manager
                .as_ref()
                .ok_or_else(windows::core::Error::from_win32)?
                .ResetDevice(
                    self.device
                        .as_ref()
                        .ok_or_else(windows::core::Error::from_win32)?,
                    reset_token,
                )?;
        }
        self.device_manager = device_manager;
        self.create_swap_chain()?;
        self.create_engine()?;
        if unsafe { SetTimer(Some(self.window), FRAME_TIMER_ID, FRAME_INTERVAL_MS, None) } == 0 {
            return Err(windows::core::Error::from_win32());
        }
        Ok(())
    }

    fn create_swap_chain(&mut self) -> Result<()> {
        let device = self
            .device
            .as_ref()
            .ok_or_else(windows::core::Error::from_win32)?;
        let dxgi_device: IDXGIDevice = device.cast()?;
        let adapter = unsafe { dxgi_device.GetAdapter()? };
        let factory: IDXGIFactory2 = unsafe { adapter.GetParent()? };

        let mut client = RECT::default();
        unsafe { GetClientRect(self.window, &mut client)? };
        let width = (client.right - client.left).max(1) as u32;
        let height = (client.bottom - client.top).max(1) as u32;
        let desc = windows::Win32::Graphics::Dxgi::DXGI_SWAP_CHAIN_DESC1 {
            Width: width,
            Height: height,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            Stereo: BOOL(0),
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 2,
            Scaling: DXGI_SCALING_STRETCH,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
            AlphaMode: DXGI_ALPHA_MODE_IGNORE,
            Flags: 0,
        };
        let swap_chain =
            unsafe { factory.CreateSwapChainForHwnd(device, self.window, &desc, None, None)? };
        self.swap_chain = Some(swap_chain);
        Ok(())
    }

    fn create_engine(&mut self) -> Result<()> {
        let mut attributes: Option<IMFAttributes> = None;
        unsafe { MFCreateAttributes(&mut attributes, 4)? };
        let attributes = attributes.ok_or_else(windows::core::Error::from_win32)?;
        unsafe {
            attributes.SetUnknown(
                &MF_MEDIA_ENGINE_DXGI_MANAGER,
                self.device_manager
                    .as_ref()
                    .ok_or_else(windows::core::Error::from_win32)?,
            )?;
            attributes.SetUINT32(
                &MF_MEDIA_ENGINE_VIDEO_OUTPUT_FORMAT,
                DXGI_FORMAT_B8G8R8A8_UNORM.0 as u32,
            )?;
        }

        let factory: IMFMediaEngineClassFactory = unsafe {
            CoCreateInstance(
                &windows::Win32::Media::MediaFoundation::CLSID_MFMediaEngineClassFactory,
                None,
                CLSCTX_INPROC_SERVER,
            )?
        };
        let engine = unsafe { factory.CreateInstance(0, &attributes)? };
        let engine_ex: IMFMediaEngineEx = engine.cast()?;
        unsafe {
            engine.SetLoop(true)?;
            engine.SetMuted(self.muted)?;
            engine.SetVolume(if self.muted { 0.0 } else { self.volume })?;
        }
        self.engine = Some(engine);
        self.engine_ex = Some(engine_ex);
        Ok(())
    }

    pub fn open(&mut self, path: &Path) -> Result<()> {
        let engine = self
            .engine
            .as_ref()
            .ok_or_else(windows::core::Error::from_win32)?;
        let url = file_url(path)?;
        let source = BSTR::from(url.as_str());
        self.metadata_ready = false;
        self.audio_streams.clear();
        self.last_frame_time = None;
        unsafe {
            engine.SetLoop(true)?;
            engine.SetMuted(self.muted)?;
            engine.SetVolume(if self.muted { 0.0 } else { self.volume })?;
            engine.SetSource(&source)?;
        }
        Ok(())
    }

    pub fn set_muted(&mut self, muted: bool) -> Result<()> {
        self.muted = muted;
        if let Some(engine) = self.engine.as_ref() {
            unsafe {
                engine.SetMuted(muted)?;
                engine.SetVolume(if muted { 0.0 } else { self.volume })?;
            }
        }
        if self.metadata_ready {
            self.update_audio_selection()?;
        }
        Ok(())
    }

    pub fn set_volume(&mut self, volume: f64) -> Result<()> {
        self.volume = volume.clamp(0.0, 1.0);
        if let Some(engine) = self.engine.as_ref() {
            unsafe { engine.SetVolume(if self.muted { 0.0 } else { self.volume })? };
        }
        Ok(())
    }

    pub fn set_scaling(&mut self, scaling: ScalingMode) {
        self.scaling = scaling;
    }

    pub fn set_paused(&mut self, paused: bool) -> Result<()> {
        self.paused = paused;
        let engine = self
            .engine
            .as_ref()
            .ok_or_else(windows::core::Error::from_win32)?;
        unsafe {
            if paused {
                engine.Pause()?;
            } else {
                engine.Play()?;
            }
        }
        Ok(())
    }

    pub fn resize(&self) -> Result<()> {
        if let Some(swap_chain) = self.swap_chain.as_ref() {
            unsafe {
                swap_chain.ResizeBuffers(
                    0,
                    0,
                    0,
                    DXGI_FORMAT(0),
                    windows::Win32::Graphics::Dxgi::DXGI_SWAP_CHAIN_FLAG(0),
                )?;
            }
        }
        Ok(())
    }

    pub fn render(&mut self) -> Result<()> {
        let Some(engine) = self.engine.clone() else {
            return Ok(());
        };
        if self.paused || unsafe { engine.GetReadyState() < 2 } {
            return Ok(());
        }
        if !self.metadata_ready {
            self.metadata_ready = true;
            self.update_audio_selection()?;
        }

        let mut presentation_time = 0_i64;
        let tick_result = unsafe {
            (Interface::vtable(&engine).OnVideoStreamTick)(
                Interface::as_raw(&engine),
                &mut presentation_time,
            )
        };
        if tick_result == HRESULT(1) {
            return Ok(());
        }
        tick_result.ok()?;
        if self.last_frame_time == Some(presentation_time) {
            return Ok(());
        }
        self.last_frame_time = Some(presentation_time);

        let swap_chain = self
            .swap_chain
            .as_ref()
            .ok_or_else(windows::core::Error::from_win32)?;
        let surface =
            unsafe { swap_chain.GetBuffer::<windows::Win32::Graphics::Dxgi::IDXGISurface>(0)? };
        let surface_unknown = surface.cast::<windows::core::IUnknown>()?;
        let mut client = RECT::default();
        unsafe { GetClientRect(self.window, &mut client)? };
        let (source, destination) = self.calculate_rects(client);
        let border = MFARGB {
            rgbBlue: 0,
            rgbGreen: 0,
            rgbRed: 0,
            rgbAlpha: 255,
        };
        unsafe {
            engine.TransferVideoFrame(
                &surface_unknown,
                Some(&source),
                &destination,
                Some(&border),
            )?;
            swap_chain.Present(1, DXGI_PRESENT(0)).ok()?;
        }
        Ok(())
    }

    fn calculate_rects(&self, client: RECT) -> (MFVideoNormalizedRect, RECT) {
        let width = (client.right - client.left).max(1) as f32;
        let height = (client.bottom - client.top).max(1) as f32;
        let mut source = MFVideoNormalizedRect {
            left: 0.0,
            top: 0.0,
            right: 1.0,
            bottom: 1.0,
        };
        let mut destination = RECT {
            left: 0,
            top: 0,
            right: width as i32,
            bottom: height as i32,
        };
        let Some(engine) = self.engine.as_ref() else {
            return (source, destination);
        };
        let mut video_width = 0;
        let mut video_height = 0;
        if unsafe { engine.GetNativeVideoSize(Some(&mut video_width), Some(&mut video_height)) }
            .is_err()
            || video_width == 0
            || video_height == 0
            || self.scaling == ScalingMode::Stretch
        {
            return (source, destination);
        }
        let video_ratio = video_width as f32 / video_height as f32;
        let target_ratio = width / height;
        match self.scaling {
            ScalingMode::Fit => {
                let (draw_width, draw_height) = if video_ratio > target_ratio {
                    (width, width / video_ratio)
                } else {
                    (height * video_ratio, height)
                };
                let left = ((width - draw_width) / 2.0) as i32;
                let top = ((height - draw_height) / 2.0) as i32;
                destination = RECT {
                    left,
                    top,
                    right: left + draw_width as i32,
                    bottom: top + draw_height as i32,
                };
            }
            ScalingMode::Fill if video_ratio > target_ratio => {
                let visible_width = target_ratio / video_ratio;
                source.left = (1.0 - visible_width) / 2.0;
                source.right = source.left + visible_width;
            }
            ScalingMode::Fill => {
                let visible_height = video_ratio / target_ratio;
                source.top = (1.0 - visible_height) / 2.0;
                source.bottom = source.top + visible_height;
            }
            ScalingMode::Stretch => {}
        }
        (source, destination)
    }

    fn update_audio_selection(&mut self) -> Result<()> {
        let Some(engine) = self.engine_ex.as_ref() else {
            return Ok(());
        };
        let count = unsafe { engine.GetNumberOfStreams()? };
        self.audio_streams.clear();
        for index in 0..count {
            let Ok(mut value) = (unsafe { engine.GetStreamAttribute(index, &MF_MT_MAJOR_TYPE) })
            else {
                continue;
            };
            let is_audio = unsafe {
                let variant = &value.Anonymous.Anonymous;
                variant.vt == VT_CLSID
                    && !variant.Anonymous.puuid.is_null()
                    && *variant.Anonymous.puuid == MFMediaType_Audio
            };
            unsafe {
                let _ = PropVariantClear(&mut value);
            }
            if is_audio {
                self.audio_streams.push(index);
            }
        }
        for index in &self.audio_streams {
            unsafe { engine.SetStreamSelection(*index, !self.muted)? };
        }
        if !self.audio_streams.is_empty() {
            unsafe { engine.ApplyStreamSelections()? };
        }
        Ok(())
    }

    pub fn shutdown(&mut self) {
        unsafe {
            let _ = KillTimer(Some(self.window), FRAME_TIMER_ID);
        }
        if let Some(engine) = self.engine.as_ref() {
            unsafe {
                let _ = engine.Shutdown();
            }
        }
        self.engine_ex = None;
        self.engine = None;
        self.swap_chain = None;
        self.device_manager = None;
        self.context = None;
        self.device = None;
        self.audio_streams.clear();
    }
}

impl Drop for MediaEnginePlayer {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn file_url(path: &Path) -> Result<String> {
    let path = std::fs::canonicalize(path).map_err(|error| {
        windows::core::Error::new(
            windows::core::HRESULT(0x80070002_u32 as i32),
            format!("The video file is unavailable: {error}"),
        )
    })?;
    let path = path.to_string_lossy().replace('\\', "/");
    let prefix = if path.starts_with("//") {
        "file:"
    } else {
        "file:///"
    };
    let mut result = String::with_capacity(prefix.len() + path.len() * 3);
    result.push_str(prefix);
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~' | b'/' | b':') {
            result.push(byte as char);
        } else {
            result.push('%');
            result.push_str(&format!("{byte:02X}"));
        }
    }
    Ok(result)
}
