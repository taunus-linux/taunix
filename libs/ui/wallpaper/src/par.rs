//! Rayon where there are threads; the same calls run in order without the `parallel` feature (the
//! web build).
#[cfg(feature = "parallel")]
pub use rayon::prelude::*;

#[cfg(not(feature = "parallel"))]
pub trait SerialSlice<T> {
    fn par_chunks_mut(&mut self, n: usize) -> std::slice::ChunksMut<'_, T>;
    fn par_chunks(&self, n: usize) -> std::slice::Chunks<'_, T>;
    fn par_iter(&self) -> std::slice::Iter<'_, T>;
}

#[cfg(not(feature = "parallel"))]
impl<T> SerialSlice<T> for [T] {
    fn par_chunks_mut(&mut self, n: usize) -> std::slice::ChunksMut<'_, T> {
        self.chunks_mut(n)
    }
    fn par_chunks(&self, n: usize) -> std::slice::Chunks<'_, T> {
        self.chunks(n)
    }
    fn par_iter(&self) -> std::slice::Iter<'_, T> {
        self.iter()
    }
}
