use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};

#[derive(Clone)]
pub(super) struct Reply {
    status: &'static str,
    link: Option<&'static str>,
    body: Vec<u8>,
    lost_bytes: usize,
}

impl Reply {
    pub(super) fn ok(body: impl Into<Vec<u8>>) -> Self {
        Self {
            status: "200 OK",
            link: None,
            body: body.into(),
            lost_bytes: 0,
        }
    }

    pub(super) fn status(status: &'static str) -> Self {
        Self {
            status,
            ..Self::ok("{}")
        }
    }

    pub(super) fn link(self, link: Option<&'static str>) -> Self {
        Self { link, ..self }
    }

    pub(super) fn cut_off(self) -> Self {
        Self { lost_bytes: 1, ..self }
    }

    fn send(&self, stream: &mut TcpStream) -> std::io::Result<()> {
        let length = self.body.len() + self.lost_bytes;
        let link = self.link.map_or_default(|link| format!("link: {link}\r\n"));
        let head = format!(
            "HTTP/1.1 {}\r\ncontent-length: {length}\r\nconnection: close\r\n{link}\r\n",
            self.status
        );
        stream.write_all(head.as_bytes())?;
        stream.write_all(&self.body)
    }
}

pub(super) struct FakeSite {
    pub(super) base: String,
    requests: Arc<Mutex<Vec<String>>>,
}

impl FakeSite {
    pub(super) fn new(reply: impl Fn(&str) -> Reply + Send + 'static) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind fake site");
        let base = format!("http://{}", listener.local_addr().expect("local addr"));
        let requests = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&requests);
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let lines = BufReader::new(&stream).lines().map_while(Result::ok);
                let head: Vec<String> = lines.take_while(|line| !line.is_empty()).collect();
                let Some(path) = head.first().and_then(|line| line.split(' ').nth(1)) else {
                    continue;
                };
                let answer = reply(path);
                log.lock().expect("lock requests").push(head.join("\n"));
                drop(answer.send(&mut stream));
            }
        });
        Self { base, requests }
    }

    pub(super) fn take_requests(&self) -> Vec<String> {
        std::mem::take(&mut *self.requests.lock().expect("lock requests"))
    }

    pub(super) fn take_paths(&self) -> Vec<String> {
        let path = |head: String| head.split(' ').nth(1).expect("path").to_owned();
        self.take_requests().into_iter().map(path).collect()
    }
}
