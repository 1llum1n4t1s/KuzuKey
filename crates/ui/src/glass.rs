use shared::AppearanceConfig;
use tao::event_loop::EventLoopProxy;
use windows::core::{Interface as _, Result};
use windows::System::DispatcherQueueController;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_USE_HOSTBACKDROPBRUSH};
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::System::WinRT::{
    CreateDispatcherQueueController, DispatcherQueueOptions, DQTAT_COM_NONE, DQTYPE_THREAD_CURRENT,
};
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::{
    Compositor, ContainerVisual, RectangleClip, SpriteVisual, VisualCollection,
};
use windows::UI::ViewManagement::UISettings;
use windows_numerics::{Vector2, Vector3};

use crate::UserEvent;

#[derive(Debug, Clone, Copy, PartialEq, serde::Deserialize)]
pub struct Panel {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub radii: [f64; 4],
}

struct Compositing {
    compositor: Compositor,
    _queue: DispatcherQueueController,
}

impl Compositing {
    fn new() -> Result<Self> {
        let options = DispatcherQueueOptions {
            dwSize: std::mem::size_of::<DispatcherQueueOptions>() as u32,
            threadType: DQTYPE_THREAD_CURRENT,
            apartmentType: DQTAT_COM_NONE,
        };
        let queue = unsafe { CreateDispatcherQueueController(options)? };
        Ok(Self {
            compositor: Compositor::new()?,
            _queue: queue,
        })
    }
}

struct Glass {
    compositor: Compositor,
    _target: DesktopWindowTarget,
    visuals: VisualCollection,
    shown: Vec<(Panel, f64)>,
}

impl Glass {
    fn new(compositing: &Compositing, window: HWND) -> Result<Self> {
        let enabled = windows::core::BOOL::from(true);
        unsafe {
            DwmSetWindowAttribute(
                window,
                DWMWA_USE_HOSTBACKDROPBRUSH,
                (&raw const enabled).cast(),
                std::mem::size_of_val(&enabled) as u32,
            )?;
        }
        let compositor = compositing.compositor.clone();
        let interop: ICompositorDesktopInterop = compositor.cast()?;
        let target = unsafe { interop.CreateDesktopWindowTarget(window, false)? };
        let root: ContainerVisual = compositor.CreateContainerVisual()?;
        target.SetRoot(&root)?;
        Ok(Self {
            visuals: root.Children()?,
            compositor,
            _target: target,
            shown: Vec::new(),
        })
    }

    fn show(&mut self, panels: &[Panel], scale: f64) -> Result<()> {
        let next: Vec<(Panel, f64)> = panels.iter().map(|panel| (*panel, scale)).collect();
        if next == self.shown {
            return Ok(());
        }
        self.shown.clear();
        self.visuals.RemoveAll()?;
        for panel in panels {
            self.visuals.InsertAtTop(&self.pane(panel, scale)?)?;
        }
        self.shown = next;
        Ok(())
    }

    fn pane(&self, panel: &Panel, scale: f64) -> Result<SpriteVisual> {
        let px = |value: f64| (value * scale) as f32;
        let visual = self.compositor.CreateSpriteVisual()?;
        visual.SetBrush(&self.compositor.CreateHostBackdropBrush()?)?;
        visual.SetOffset(Vector3 {
            x: px(panel.x),
            y: px(panel.y),
            z: 0.0,
        })?;
        visual.SetSize(Vector2 {
            x: px(panel.width),
            y: px(panel.height),
        })?;
        let [top_left, top_right, bottom_right, bottom_left] = panel.radii.map(|radius| Vector2 {
            x: px(radius),
            y: px(radius),
        });
        let clip: RectangleClip = self.compositor.CreateRectangleClipWithSidesAndRadius(
            0.0,
            0.0,
            px(panel.width),
            px(panel.height),
            top_left,
            top_right,
            bottom_right,
            bottom_left,
        )?;
        visual.SetClip(&clip)?;
        Ok(visual)
    }
}

struct Windows {
    candidate: Glass,
    indicator: Glass,
    _compositing: Compositing,
}

pub struct Surfaces {
    windows: Option<Windows>,
    failed: bool,
    proxy: EventLoopProxy<UserEvent>,
}

impl Surfaces {
    pub fn new(proxy: EventLoopProxy<UserEvent>) -> Self {
        Self {
            windows: None,
            failed: false,
            proxy,
        }
    }

    pub fn usable(
        &mut self,
        mut config: AppearanceConfig,
        settings: Option<&UISettings>,
        candidate: HWND,
        indicator: HWND,
    ) -> AppearanceConfig {
        config.liquid_glass = config.liquid_glass
            && !self.failed
            && shared::supports_liquid_glass()
            && settings
                .and_then(|settings| settings.AdvancedEffectsEnabled().ok())
                .unwrap_or(false)
            && self.prepare(candidate, indicator);
        config
    }

    fn prepare(&mut self, candidate: HWND, indicator: HWND) -> bool {
        if self.windows.is_some() {
            return true;
        }
        let created = Compositing::new().and_then(|compositing| {
            Ok(Windows {
                candidate: Glass::new(&compositing, candidate)?,
                indicator: Glass::new(&compositing, indicator)?,
                _compositing: compositing,
            })
        });
        match created {
            Ok(windows) => self.windows = Some(windows),
            Err(error) => self.fail(&error),
        }
        self.windows.is_some()
    }

    pub fn show_candidate(&mut self, panels: &[Panel], scale: f64) {
        self.show(|windows| windows.candidate.show(panels, scale));
    }

    pub fn show_indicator(&mut self, panels: &[Panel], scale: f64) {
        self.show(|windows| windows.indicator.show(panels, scale));
    }

    fn show(&mut self, show: impl FnOnce(&mut Windows) -> Result<()>) {
        if let Some(Err(error)) = self.windows.as_mut().map(show) {
            self.fail(&error);
            let _ = self.proxy.send_event(UserEvent::GlassFailed);
        }
    }

    fn fail(&mut self, error: &windows::core::Error) {
        shared::log_error!("The glass is unavailable: {:#010x}", error.code().0);
        self.failed = true;
        if let Some(windows) = self.windows.take() {
            let _ = windows.candidate.visuals.RemoveAll();
            let _ = windows.indicator.visuals.RemoveAll();
        }
    }
}
