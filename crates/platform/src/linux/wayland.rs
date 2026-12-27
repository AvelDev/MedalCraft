//! Monitors of a Wayland session. They are known without asking; their pictures are not.
use crate::displays::DisplayInfo;
use smithay_client_toolkit::{
    delegate_output, delegate_registry,
    output::{OutputHandler, OutputInfo, OutputState},
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
};
use wayland_client::{
    Connection, QueueHandle,
    globals::registry_queue_init,
    protocol::wl_output::{Transform, WlOutput},
};

struct Monitors {
    registry: RegistryState,
    outputs: OutputState,
}

impl OutputHandler for Monitors {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.outputs
    }
    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: WlOutput) {}
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: WlOutput) {}
    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: WlOutput) {}
}

impl ProvidesRegistryState for Monitors {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry
    }
    registry_handlers![OutputState];
}

delegate_output!(Monitors);
delegate_registry!(Monitors);

fn describe(info: &OutputInfo) -> Option<DisplayInfo> {
    let mode = info.modes.iter().find(|m| m.current)?;
    let (mut width, mut height) = mode.dimensions;
    // Turned by a quarter.
    if matches!(
        info.transform,
        Transform::_90 | Transform::_270 | Transform::Flipped90 | Transform::Flipped270
    ) {
        (width, height) = (height, width);
    }
    let name = info.name.clone().unwrap_or_default();
    let title = format!("{} {}", info.make.trim(), info.model.trim());
    let title = title.trim().to_owned();
    let (x, y) = info.logical_position.unwrap_or(info.location);
    Some(DisplayInfo {
        index: 0,
        id: format!("{title}#{name}"),
        name,
        title,
        handle: 0,
        x,
        y,
        width: width.try_into().ok()?,
        height: height.try_into().ok()?,
        primary: false,
        ..DisplayInfo::default()
    })
}

fn ask() -> Result<Vec<DisplayInfo>, Box<dyn std::error::Error>> {
    let connection = Connection::connect_to_env()?;
    let (globals, mut queue) = registry_queue_init(&connection)?;
    let handle = queue.handle();
    let mut state = Monitors {
        registry: RegistryState::new(&globals),
        outputs: OutputState::new(&globals, &handle),
    };
    // The second one brings what the first one asked for.
    for _ in 0..2 {
        queue.roundtrip(&mut state)?;
    }
    let infos = state.outputs.outputs();
    let infos = infos.filter_map(|o| state.outputs.info(&o));
    Ok(in_order(infos.filter_map(|i| describe(&i)).collect()))
}

/// The one in the corner stands for the main one, which Wayland does not know.
fn in_order(mut found: Vec<DisplayInfo>) -> Vec<DisplayInfo> {
    found.sort_by_key(|m| (m.x, m.y));
    for (index, m) in (0..).zip(&mut found) {
        m.index = index;
        m.primary = index == 0;
    }
    found
}

pub fn monitors() -> Vec<DisplayInfo> {
    ask().unwrap_or_else(|e| {
        tracing::debug!(error = %e, "Wayland did not tell about the monitors");
        Vec::new()
    })
}
