//! ureq's size check includes the status line and terminating empty line, but
//! can occur just after a parse on the last socket read. Guard its plaintext
//! input as well, so an oversized head is never handed to the header parser.
//! One final response per fresh connection; informational heads are unsupported.

use ureq::{
    unversioned::transport::{Buffers, ConnectionDetails, Connector, NextTimeout, Transport},
    Error,
};

pub(super) const MAX_HEAD: usize = 64 * 1024;

#[derive(Debug)]
pub(super) struct HeadLimit;

impl<T: Transport> Connector<T> for HeadLimit {
    type Out = Limited<T>;
    fn connect(
        &self,
        _: &ConnectionDetails,
        socket: Option<T>,
    ) -> Result<Option<Self::Out>, Error> {
        Ok(socket.map(|inner| Limited {
            inner,
            scanned: Some(0),
        }))
    }
}

#[derive(Debug)]
pub(super) struct Limited<T> {
    inner: T,
    scanned: Option<usize>,
}

impl<T: Transport> Transport for Limited<T> {
    fn buffers(&mut self) -> &mut dyn Buffers {
        self.inner.buffers()
    }
    fn transmit_output(&mut self, n: usize, timeout: NextTimeout) -> Result<(), Error> {
        self.inner.transmit_output(n, timeout)
    }
    fn await_input(&mut self, timeout: NextTimeout) -> Result<bool, Error> {
        let progress = self.inner.await_input(timeout)?;
        if let Some(from) = self.scanned {
            let input = self.inner.buffers().input();
            if input.len() >= 10
                && (!matches!(&input[..9], b"HTTP/1.1 " | b"HTTP/1.0 ")
                    || !matches!(input[9], b'2'..=b'5'))
            {
                return Err(Error::Io(super::invalid("unsupported HTTP status line")));
            }
            let end = input.len().min(MAX_HEAD);
            for i in from..end {
                if input[i] == b'\n' {
                    if i == 0 || input[i - 1] != b'\r' {
                        return Err(Error::Io(super::invalid("invalid HTTP line ending")));
                    }
                    if input[..=i].ends_with(b"\r\n\r\n") {
                        self.scanned = None;
                        break;
                    }
                }
            }
            if self.scanned.is_some() {
                if end == MAX_HEAD {
                    return Err(Error::LargeResponseHeader(input.len(), MAX_HEAD));
                }
                self.scanned = Some(end);
            }
        }
        Ok(progress)
    }
    fn is_open(&mut self) -> bool {
        self.inner.is_open()
    }
    fn is_tls(&self) -> bool {
        self.inner.is_tls()
    }
}
