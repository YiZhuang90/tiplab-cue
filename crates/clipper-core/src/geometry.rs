use serde::{Deserialize, Serialize};
use std::io;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub struct SelectionRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub monitor_id: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub struct Monitor {
    pub id: String,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub scale_factor: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PhysicalRect {
    pub x: i32,
    pub y: i32,
    pub rel_x: u32,
    pub rel_y: u32,
    pub width: u32,
    pub height: u32,
}

pub fn clamp_region_to_monitor(
    region: &SelectionRect,
    monitor: &Monitor,
) -> io::Result<SelectionRect> {
    if region.monitor_id != monitor.id
        || !monitor.scale_factor.is_finite()
        || monitor.scale_factor <= 0.0
        || [region.x, region.y, region.width, region.height]
            .iter()
            .any(|v| !v.is_finite())
        || region.width <= 0.0
        || region.height <= 0.0
        || monitor.width < 64
        || monitor.height < 64
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid selection or monitor",
        ));
    }
    fn axis(start: f64, size: f64, limit: f64, min: f64) -> (f64, f64) {
        let end = (start + size).clamp(0.0, limit);
        let start = start.clamp(0.0, limit - min);
        (start, (end - start).clamp(min, (limit - start).max(min)))
    }
    let scale = monitor.scale_factor;
    let (x, width) = axis(
        region.x,
        region.width,
        f64::from(monitor.width) / scale,
        64.0 / scale,
    );
    let (y, height) = axis(
        region.y,
        region.height,
        f64::from(monitor.height) / scale,
        64.0 / scale,
    );
    Ok(SelectionRect {
        x,
        y,
        width,
        height,
        monitor_id: monitor.id.clone(),
    })
}

pub fn physical_region(region: &SelectionRect, monitor: &Monitor) -> io::Result<PhysicalRect> {
    let css = clamp_region_to_monitor(region, monitor)?;
    fn axis(start: f64, length: f64, scale: f64, limit: u32) -> (u32, u32) {
        let limit = limit & !1;
        let rounded = (start * scale).round() as u32;
        let offset = (rounded + (rounded & 1)).min(limit - 64);
        let end = (((start + length) * scale).round() as u32 & !1).min(limit);
        let size = ((length * scale / 2.0).round() as u32)
            .saturating_mul(2)
            .max(64);
        (offset, size.min(end.saturating_sub(offset).max(64)))
    }
    let (rel_x, width) = axis(css.x, css.width, monitor.scale_factor, monitor.width);
    let (rel_y, height) = axis(css.y, css.height, monitor.scale_factor, monitor.height);
    let absolute = |origin: i32, offset: u32| {
        i32::try_from(i64::from(origin) + i64::from(offset))
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "monitor coordinate overflow"))
    };
    Ok(PhysicalRect {
        x: absolute(monitor.x, rel_x)?,
        y: absolute(monitor.y, rel_y)?,
        rel_x,
        rel_y,
        width,
        height,
    })
}

pub fn scaled_size(
    width: u32,
    height: u32,
    max_edge: Option<u32>,
    scale_percent: u8,
) -> (u32, u32) {
    let edge = width.max(height).max(1);
    let ratio = (f64::from(scale_percent) / 100.0)
        .min(max_edge.map_or(1.0, |cap| f64::from(cap & !1) / f64::from(edge)))
        .min(1.0);
    let even = |size| {
        ((f64::from(size) * ratio / 2.0).round() as u32)
            .saturating_mul(2)
            .max(2)
    };
    (even(width), even(height))
}
