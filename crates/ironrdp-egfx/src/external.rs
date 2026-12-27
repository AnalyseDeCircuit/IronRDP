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

// Keep the raster path a plain Vec. Only shared reads of a retained
// desktop (for example, a cache copy before a bitmap write) need OnceLock.
#[derive(Debug, Default)]
pub struct Pixels {
    cpu: Vec<u8>,
    retained: Option<Retained>,
}

#[derive(Debug)]
struct Retained {
    desktop: Desktop,
    bgra: bool,
    snapshot: OnceLock<Vec<u8>>,
}
impl Retained {
    fn len(&self) -> usize {
        let (w, h) = self.desktop.size();
        usize::from(w) * usize::from(h) * 4
    }

    fn read(&self) -> Vec<u8> {
        match self.desktop.read(self.bgra) {
            Ok(bytes) if bytes.len() == self.len() => bytes,
            _ => {
                tracing::error!("External surface readback failed; clearing unavailable pixels");
                vec![0; self.len()]
            }
        }
    }
}
impl From<Vec<u8>> for Pixels {
    fn from(cpu: Vec<u8>) -> Self {
        Self { cpu, retained: None }
    }
}
impl Pixels {
    pub fn new(desktop: Desktop, bgra: bool) -> Self {
        Self {
            cpu: Vec::new(),
            retained: Some(Retained {
                desktop,
                bgra,
                snapshot: OnceLock::new(),
            }),
        }
    }
    pub fn external(&self) -> Option<&Desktop> {
        self.retained.as_ref().map(|p| &p.desktop)
    }
    pub fn len(&self) -> usize {
        self.retained.as_ref().map_or(self.cpu.len(), Retained::len)
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    #[cold]
    fn enter_raster(&mut self) {
        if let Some(mut source) = self.retained.take() {
            self.cpu = source.snapshot.take().unwrap_or_else(|| source.read());
        }
    }
}
impl Deref for Pixels {
    type Target = Vec<u8>;
    fn deref(&self) -> &Vec<u8> {
        match &self.retained {
            Some(source) => source.snapshot.get_or_init(|| source.read()),
            None => &self.cpu,
        }
    }
}
impl DerefMut for Pixels {
    fn deref_mut(&mut self) -> &mut Vec<u8> {
        if self.retained.is_some() {
            self.enter_raster();
        }
        &mut self.cpu
    }
}
