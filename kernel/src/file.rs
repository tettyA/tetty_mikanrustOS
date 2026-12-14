pub trait FileDescriptor {
    fn read(&mut self, buf: &mut [u8]) -> usize;
}
