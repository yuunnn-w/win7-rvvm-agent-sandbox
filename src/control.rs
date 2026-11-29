// SPDX-License-Identifier: GPL-3.0-only
use crate::error::{Error, ErrorCode, Result};
use crate::json::Json;
use std::io::{Read, Write};
use std::net::{Ipv4Addr, Shutdown, SocketAddr, SocketAddrV4, TcpStream};
use std::time::Duration;

const MAX_HEADER: usize = 64 * 1024;

pub struct Connection {
    stream: Option<TcpStream>,
}

impl Connection {
    pub fn connect(port: u16, timeout_seconds: u64) -> Result<Self> {
        let address = SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::LOCALHOST, port));
        let timeout = Duration::from_secs(timeout_seconds.clamp(1, 30));
        let stream = TcpStream::connect_timeout(&address, timeout)
            .map_err(|error| Error::io(format!("connect local VM control port {}", port), error))?;
        stream
            .set_nodelay(true)
            .map_err(|error| Error::io("configure control TCP", error))?;
        stream
            .set_read_timeout(Some(timeout))
            .and_then(|_| stream.set_write_timeout(Some(timeout)))
            .map_err(|error| Error::io("configure control timeout", error))?;
        Ok(Self {
            stream: Some(stream),
        })
    }

    pub fn call(&mut self, request: Json) -> Result<Json> {
        let stream = self.stream.as_mut().expect("control stream is present");
        write_json(stream, &request)?;
        stream
            .flush()
            .map_err(|error| Error::io("flush control request", error))?;
        let response = read_json(stream)?;
        ensure_ok(&response)?;
        Ok(response)
    }

    pub fn tunnel(mut self, request: Json) -> Result<TcpStream> {
        let stream = self.stream.as_mut().expect("control stream is present");
        write_json(stream, &request)?;
        stream
            .flush()
            .map_err(|error| Error::io("start tunnel", error))?;
        let response = read_json(stream)?;
        ensure_ok(&response)?;
        stream
            .set_read_timeout(None)
            .and_then(|_| stream.set_write_timeout(None))
            .map_err(|error| Error::io("clear tunnel timeout", error))?;
        Ok(self.stream.take().expect("control stream is present"))
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        if let Some(stream) = self.stream.take() {
            let _ = stream.shutdown(Shutdown::Both);
        }
    }
}

pub fn write_json<W: Write>(writer: &mut W, value: &Json) -> Result<()> {
    let bytes = value.render();
    if bytes.len() > MAX_HEADER {
        return Err(Error::new(
            ErrorCode::Configuration,
            "control request header is too large",
        ));
    }
    writer
        .write_all(&(bytes.len() as u32).to_be_bytes())
        .and_then(|_| writer.write_all(bytes.as_bytes()))
        .map_err(|error| Error::io("write control header", error))
}

pub fn read_json<R: Read>(reader: &mut R) -> Result<Json> {
    let mut length = [0u8; 4];
    reader
        .read_exact(&mut length)
        .map_err(|error| Error::io("read control header length", error))?;
    let length = u32::from_be_bytes(length) as usize;
    if length == 0 || length > MAX_HEADER {
        return Err(Error::new(
            ErrorCode::Remote,
            "invalid control header length",
        ));
    }
    let mut bytes = vec![0u8; length];
    reader
        .read_exact(&mut bytes)
        .map_err(|error| Error::io("read control header", error))?;
    let text = String::from_utf8(bytes)
        .map_err(|_| Error::new(ErrorCode::Remote, "control header is not UTF-8"))?;
    Json::parse(&text)
}

pub fn write_chunk<W: Write>(writer: &mut W, data: &[u8]) -> Result<()> {
    if data.is_empty() || data.len() > u32::MAX as usize {
        return Err(Error::new(
            ErrorCode::Configuration,
            "invalid control chunk length",
        ));
    }
    writer
        .write_all(&(data.len() as u32).to_be_bytes())
        .and_then(|_| writer.write_all(data))
        .map_err(|error| Error::io("write control data", error))
}

fn ensure_ok(response: &Json) -> Result<()> {
    if response.get("ok").and_then(Json::as_bool) == Some(true) {
        return Ok(());
    }
    Err(Error::new(
        ErrorCode::Remote,
        response
            .get("error")
            .and_then(Json::as_str)
            .unwrap_or("guest control request failed"),
    ))
}

pub fn health(port: u16) -> Result<String> {
    let response =
        Connection::connect(port, 30)?.call(Json::object([("op", Json::string("health"))]))?;
    Ok(response
        .get("health")
        .cloned()
        .unwrap_or(Json::Null)
        .render())
}

pub fn poweroff(port: u16) -> Result<()> {
    let reply =
        Connection::connect(port, 10)?.call(Json::object([("op", Json::string("poweroff"))]))?;
    // A guest that answers but never powers off is otherwise invisible from the host.
    eprintln!("agent-vm: poweroff reply: {}", reply.render());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_and_binary_chunks_round_trip() {
        let value = Json::object([
            ("op", Json::string("test")),
            ("data", Json::string("中文\0")),
        ]);
        let mut bytes = Vec::new();
        write_json(&mut bytes, &value).unwrap();
        write_chunk(&mut bytes, &[0, 1, 2, 255]).unwrap();
        assert_eq!(read_json(&mut &bytes[..]).unwrap(), value);
        let mut input = &bytes[value.render().len() + 4..];
        let mut length = [0u8; 4];
        input.read_exact(&mut length).unwrap();
        assert_eq!(u32::from_be_bytes(length), 4);
        let mut data = [0u8; 4];
        input.read_exact(&mut data).unwrap();
        assert_eq!(data, [0, 1, 2, 255]);
    }
}
