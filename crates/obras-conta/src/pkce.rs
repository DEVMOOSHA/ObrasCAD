//! PKCE (RFC 7636, S256) e o endereço da tela de login.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use ring::rand::{SecureRandom, SystemRandom};

use crate::Erro;

fn aleatorio(bytes: usize) -> Result<String, Erro> {
    let mut b = vec![0u8; bytes];
    SystemRandom::new().fill(&mut b).map_err(|_| Erro::Outro("Sem números aleatórios do sistema.".into()))?;
    Ok(URL_SAFE_NO_PAD.encode(b))
}

/// O segredo que fica no programa (43 caracteres).
pub fn verificador() -> Result<String, Erro> {
    aleatorio(32)
}

/// O que vai na tela de login: o SHA-256 do verificador.
pub fn desafio(verificador: &str) -> String {
    URL_SAFE_NO_PAD.encode(ring::digest::digest(&ring::digest::SHA256, verificador.as_bytes()))
}

/// O `state`, que amarra a volta do navegador a este pedido.
pub fn estado() -> Result<String, Erro> {
    aleatorio(16)
}

pub fn endereco_de_autorizacao(
    base: &str,
    client_id: &str,
    redirecionamento: &str,
    desafio: &str,
    estado: &str,
    escopo: &str,
    recurso: &str,
) -> Result<String, Erro> {
    let mut u = url::Url::parse(base).map_err(|e| Erro::Outro(format!("Endereço de login inválido: {e}")))?;
    u.query_pairs_mut()
        .append_pair("response_type", "code")
        .append_pair("client_id", client_id)
        .append_pair("redirect_uri", redirecionamento)
        .append_pair("code_challenge", desafio)
        .append_pair("code_challenge_method", "S256")
        .append_pair("state", estado)
        .append_pair("scope", escopo)
        .append_pair("resource", recurso);
    Ok(u.into())
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn desafio_e_o_sha256_em_base64url_sem_preenchimento() {
        // conferido fora daqui: base64.urlsafe_b64encode(hashlib.sha256(v).digest()).rstrip(b"=") no Python
        assert_eq!(desafio("dBjftJeZ4CVP-mJ92K1jj4MAnBy8nf7rGcwoFX1zc3s"), "MiSigw3cqD1WhJdIIZKKLpJrcBicGA2WXOTYhJkbl0k");
    }

    #[test]
    fn verificador_tem_o_tamanho_certo_e_muda() {
        let a = verificador().unwrap_or_default();
        let b = verificador().unwrap_or_default();
        assert_eq!(a.len(), 43);
        assert_ne!(a, b);
    }

    #[test]
    fn endereco_leva_tudo_codificado() {
        let u = endereco_de_autorizacao(
            "https://x.supabase.co/auth/v1/oauth/authorize",
            "id 1",
            "http://127.0.0.1:53742/callback",
            "d",
            "e",
            "openid email",
            "https://obras.eng.br/api/mcp",
        )
        .unwrap_or_default();
        assert!(u.starts_with("https://x.supabase.co/auth/v1/oauth/authorize?response_type=code&client_id=id+1"));
        assert!(u.contains("redirect_uri=http%3A%2F%2F127.0.0.1%3A53742%2Fcallback"));
        assert!(u.contains("code_challenge_method=S256"));
    }
}
