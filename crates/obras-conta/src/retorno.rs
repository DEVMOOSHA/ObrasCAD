//! O retorno do login neste computador: um servidor HTTP mínimo em `127.0.0.1:<porta>` que recebe `/callback?code=…&state=…`.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::Erro;

pub struct Escuta {
    ouvinte: TcpListener,
    #[cfg_attr(not(test), allow(dead_code))]
    porta: u16,
}

impl Escuta {
    pub fn abrir(porta: u16) -> Result<Escuta, Erro> {
        let ouvinte = TcpListener::bind(("127.0.0.1", porta)).map_err(|e| {
            if e.kind() == std::io::ErrorKind::AddrInUse {
                Erro::Outro(format!("A porta {porta} deste computador está ocupada (outro login aberto?). Feche o outro programa e tente de novo."))
            } else {
                Erro::Outro(format!("Não foi possível receber o retorno do login: {e}"))
            }
        })?;
        ouvinte.set_nonblocking(true).map_err(|e| Erro::Outro(e.to_string()))?;
        Ok(Escuta { ouvinte, porta })
    }

    #[cfg(test)]
    pub fn porta(&self) -> u16 {
        self.porta
    }

    /// Espera o navegador voltar com o código. Responde uma página curta ("pode fechar esta aba").
    pub fn esperar(&self, estado: &str, programa: &str, limite: Duration, cancelar: &AtomicBool) -> Result<String, Erro> {
        let inicio = Instant::now();
        loop {
            if cancelar.load(Ordering::Relaxed) {
                return Err(Erro::Cancelado("Login cancelado.".into()));
            }
            if inicio.elapsed() > limite {
                return Err(Erro::Cancelado("Tempo esgotado esperando o login no navegador (5 min).".into()));
            }
            match self.ouvinte.accept() {
                Ok((conexao, _)) => {
                    if let Some(r) = atender(conexao, estado, programa) {
                        return r;
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(100)),
                Err(e) => return Err(Erro::Outro(format!("Falha ao receber o retorno do login: {e}"))),
            }
        }
    }
}

/// Lê um pedido; `None` quando não é o `/callback` (o navegador pede o favicon, por exemplo).
fn atender(mut c: TcpStream, estado: &str, programa: &str) -> Option<Result<String, Erro>> {
    let _ = c.set_nonblocking(false);
    let _ = c.set_read_timeout(Some(Duration::from_secs(5)));
    let mut buf = Vec::new();
    let mut parte = [0u8; 2048];
    while !buf.windows(4).any(|w| w == b"\r\n\r\n") && buf.len() < 16 * 1024 {
        match c.read(&mut parte) {
            Ok(0) | Err(_) => break,
            Ok(n) => buf.extend_from_slice(&parte[..n]),
        }
    }
    let pedido = String::from_utf8_lossy(&buf);
    let alvo = pedido.lines().next().and_then(|l| l.split_whitespace().nth(1)).unwrap_or("/");
    let Some(r) = ler_callback(alvo, estado) else {
        let _ = c.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        return None;
    };
    let titulo = if r.is_ok() { "Conectado ao Obras ✓".to_string() } else { "Não foi possível conectar ao Obras".to_string() };
    let html = format!(
        "<!doctype html><meta charset=\"utf-8\"><title>{programa}</title><body style=\"font:16px system-ui;background:#1d2229;color:#e6e8eb;display:grid;place-items:center;height:100vh;margin:0\"><div style=\"text-align:center\"><h2>{titulo}</h2><p>Pode fechar esta aba e voltar ao {programa}.</p></div></body>"
    );
    let _ = c.write_all(
        format!("HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{html}", html.len())
            .as_bytes(),
    );
    Some(r)
}

/// `/callback?code=…&state=…` → o código, conferido o `state`.
pub fn ler_callback(alvo: &str, estado: &str) -> Option<Result<String, Erro>> {
    let u = url::Url::parse(&format!("http://127.0.0.1{alvo}")).ok()?;
    if u.path() != "/callback" {
        return None;
    }
    let par = |nome: &str| u.query_pairs().find(|(k, _)| k == nome).map(|(_, v)| v.into_owned());
    if let Some(e) = par("error") {
        let desc = par("error_description").unwrap_or_default();
        let msg = if e == "access_denied" { "Você não autorizou o programa no Obras.".to_string() } else { format!("{e}: {desc}") };
        return Some(Err(Erro::Cancelado(msg)));
    }
    match (par("code"), par("state")) {
        (Some(c), Some(s)) if s == estado => Some(Ok(c)),
        _ => Some(Err(Erro::Outro("Resposta inválida do login (state não confere).".into()))),
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn le_o_codigo_e_confere_o_state() {
        assert_eq!(ler_callback("/callback?code=abc&state=e1", "e1").and_then(Result::ok), Some("abc".into()));
        assert!(matches!(ler_callback("/callback?code=abc&state=outro", "e1"), Some(Err(_))));
        assert!(matches!(ler_callback("/callback?error=access_denied", "e1"), Some(Err(Erro::Cancelado(_)))));
        assert!(ler_callback("/favicon.ico", "e1").is_none());
    }

    #[test]
    fn recebe_o_retorno_de_verdade() {
        let escuta = match Escuta::abrir(53998) {
            Ok(e) => e,
            Err(_) => return, // porta ocupada na máquina do teste
        };
        let porta = escuta.porta();
        let t = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(200));
            if let Ok(mut c) = TcpStream::connect(("127.0.0.1", porta)) {
                let _ = c.write_all(b"GET /favicon.ico HTTP/1.1\r\nHost: x\r\n\r\n");
            }
            if let Ok(mut c) = TcpStream::connect(("127.0.0.1", porta)) {
                let _ = c.write_all(b"GET /callback?code=xyz&state=s HTTP/1.1\r\nHost: x\r\n\r\n");
                let mut r = String::new();
                let _ = c.read_to_string(&mut r);
                return r;
            }
            String::new()
        });
        let r = escuta.esperar("s", "Obras CAD", Duration::from_secs(5), &AtomicBool::new(false));
        assert_eq!(r, Ok("xyz".to_string()));
        let pagina = t.join().unwrap_or_default();
        assert!(pagina.contains("Conectado ao Obras"), "{pagina}");
    }
}
