//! Immutable decoder-owned desktop checkpoints. No OS handles enter the wire protocol.
use crate::decode::{DecoderResult, Yuv420Frame};
use ironrdp_pdu::geometry::ExclusiveRectangle;
use std::ops::{Deref, DerefMut};
use std::sync::{Arc, OnceLock};

pub type Desktop = Arc<dyn ExternalDesktop>;

/// Compositors return a new checkpoint, never modifying an already displayed frame.
pub trait ExternalDesktop: std::fmt::Debug + Send + Sync + std::any::Any {
    fn size(&self) -> (u16, u16);
    fn read(&self, bgra: bool) -> DecoderResult<Vec<u8>>;
    fn fill(&self, _rect: &ExclusiveRectangle, _rgba: [u8; 4]) -> Option<Desktop> {
        None
    }
    fn copy(&self, _rect: &ExclusiveRectangle, _x: u16, _y: u16) -> Option<Desktop> {
        None
    }
    fn upload(&self, _rect: &ExclusiveRectangle, _rgba: &[u8]) -> Option<Desktop> {
        None
    }
}

/// The decoder retains both the storage and the ability to recover the raw
/// planes for codecs requiring history, including auxiliary AVC444 views.
pub trait ExternalPicture: std::fmt::Debug + Send + Sync + std::any::Any {
    fn pair(
        &self,
        _auxiliary: &dyn ExternalPicture,
        _size: (u16, u16),
        _layout: crate::avc444::Avc444Layout,
    ) -> Option<Desktop> {
        None
    }
    fn size(&self) -> (u16, u16);
    fn planes(&self) -> DecoderResult<Yuv420Frame>;
    fn paint(
        &self,
        previous: Option<&Desktop>,
        size: (u16, u16),
        dest: &ExclusiveRectangle,
        regions: &[ExclusiveRectangle],
    ) -> Option<Desktop>;
}

#[derive(Debug, Default)]
pub struct Pixels {
    desktop: Option<Desktop>,
    bytes: OnceLock<Vec<u8>>,
    bgra: bool,
}
impl From<Vec<u8>> for Pixels {
    fn from(bytes: Vec<u8>) -> Self {
        Self {
            bytes: OnceLock::from(bytes),
            ..Self::default()
        }
    }
}
impl Pixels {
    pub fn new(desktop: Desktop, bgra: bool) -> Self {
        Self {
            desktop: Some(desktop),
            bgra,
            bytes: OnceLock::new(),
        }
    }
    pub fn external(&self) -> Option<&Desktop> {
        self.desktop.as_ref()
    }
    pub fn len(&self) -> usize {
        if let Some(d) = &self.desktop {
            let (w, h) = d.size();
            usize::from(w) * usize::from(h) * 4
        } else {
            self.bytes.get().map_or(0, Vec::len)
        }
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    fn ensure(&self) -> &Vec<u8> {
        self.bytes.get_or_init(|| {
            let Some(d) = &self.desktop else { return Vec::new() };
            match d.read(self.bgra) {
                Ok(bytes) if bytes.len() == self.len() => bytes,
                _ => {
                    tracing::error!("External surface readback failed; clearing unavailable pixels");
                    vec![0; self.len()]
                }
            }
        })
    }
}
impl Deref for Pixels {
    type Target = Vec<u8>;
    fn deref(&self) -> &Vec<u8> {
        self.ensure()
    }
}
impl DerefMut for Pixels {
    fn deref_mut(&mut self) -> &mut Vec<u8> {
        self.ensure();
        self.desktop = None;
        self.bytes.get_mut().expect("initialized by ensure")
    }
}
