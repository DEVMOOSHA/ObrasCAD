//! As conversas com o Obras por HTTP (ureq), sem transformar status em erro: quem chama decide.

use std::time::Duration;

use serde_json::Value;

use crate::Erro;

fn agente() -> ureq::Agent {
    ureq::Agent::config_builder()
        // Os certificados do sistema, como o craft-update (Cargo.toml).
        .tls_config(ureq::tls::TlsConfig::builder().root_certs(ureq::tls::RootCerts::PlatformVerifier).build())
        .timeout_global(Some(Duration::from_secs(60)))
        .http_status_as_error(false)
        .user_agent("obras-conta (programas do Obras)")
        .build()
        .into()
}

fn sem_conexao(e: ureq::Error) -> Erro {
    Erro::SemConexao(e.to_string())
}

fn corpo_json(r: &mut ureq::http::Response<ureq::Body>) -> Value {
    r.body_mut().read_to_string().ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(Value::Null)
}

pub fn obter_json(url: &str) -> Result<Value, Erro> {
    let mut r = agente().get(url).header("accept", "application/json").call().map_err(sem_conexao)?;
    let status = r.status().as_u16();
    if !(200..300).contains(&status) {
        return Err(Erro::SemConexao(format!("{url}: HTTP {status}")));
    }
    Ok(corpo_json(&mut r))
}

pub fn enviar_json(url: &str, corpo: &Value) -> Result<(u16, Value), Erro> {
    let mut r = agente()
        .post(url)
        .header("content-type", "application/json")
        .header("accept", "application/json")
        .send(corpo.to_string())
        .map_err(sem_conexao)?;
    Ok((r.status().as_u16(), corpo_json(&mut r)))
}

pub fn enviar_formulario(url: &str, campos: &[(&str, &str)]) -> Result<(u16, Value), Erro> {
    let corpo = url::form_urlencoded::Serializer::new(String::new()).extend_pairs(campos).finish();
    let mut r = agente()
        .post(url)
        .header("content-type", "application/x-www-form-urlencoded")
        .header("accept", "application/json")
        .send(corpo)
        .map_err(sem_conexao)?;
    Ok((r.status().as_u16(), corpo_json(&mut r)))
}

pub fn mcp(url: &str, token: &str, protocolo: &str, corpo: &Value) -> Result<(u16, String), Erro> {
    let mut r = agente()
        .post(url)
        .header("content-type", "application/json")
        .header("accept", "application/json, text/event-stream")
        .header("authorization", &format!("Bearer {token}"))
        .header("mcp-protocol-version", protocolo)
        .send(corpo.to_string())
        .map_err(sem_conexao)?;
    let status = r.status().as_u16();
    let texto = r.body_mut().read_to_string().map_err(sem_conexao)?;
    Ok((status, texto))
}

/// A resposta do MCP vem como JSON ou como eventos (`data: {...}`): fica o último evento.
pub fn ler_resposta_mcp(texto: &str) -> Option<Value> {
    serde_json::from_str(texto)
        .ok()
        .or_else(|| texto.lines().rev().filter_map(|l| l.strip_prefix("data:")).map(str::trim).find_map(|d| serde_json::from_str(d).ok()))
}

/// Baixa um arquivo (link assinado de `arquivo_baixar`) inteiro na memória.
pub fn baixar(url: &str) -> Result<Vec<u8>, Erro> {
    let mut r = agente().get(url).call().map_err(sem_conexao)?;
    let status = r.status().as_u16();
    if !(200..300).contains(&status) {
        return Err(Erro::Outro(format!("O acervo do Obras recusou o arquivo (HTTP {status}).")));
    }
    r.body_mut().with_config().limit(200 * 1024 * 1024).read_to_vec().map_err(sem_conexao)
}

/// Envia os bytes para o link assinado de `arquivo_preparar_envio` (HTTP PUT).
pub fn enviar_bytes(url: &str, tipo: &str, bytes: &[u8]) -> Result<(), Erro> {
    let r = agente().put(url).header("content-type", tipo).send(bytes).map_err(sem_conexao)?;
    let status = r.status().as_u16();
    if (200..300).contains(&status) { Ok(()) } else { Err(Erro::Outro(format!("O acervo do Obras recusou o envio (HTTP {status})."))) }
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn le_json_e_eventos() {
        assert_eq!(ler_resposta_mcp(r#"{"a":1}"#), Some(serde_json::json!({"a":1})));
        let sse = "event: message\ndata: {\"a\":1}\n\ndata: {\"a\":2}\n";
        assert_eq!(ler_resposta_mcp(sse), Some(serde_json::json!({"a":2})));
        assert_eq!(ler_resposta_mcp("<html>"), None);
    }
}
