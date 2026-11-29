//! Onde fica o que é segredo: o token de renovação e a última conferência da conta.

use std::sync::Mutex;

/// Um lugar para guardar um texto secreto.
pub trait Cofre: Send {
    fn ler(&self) -> Option<String>;
    /// `None` apaga.
    fn gravar(&self, texto: Option<&str>);
}

/// O cofre do sistema: Chaveiro (Mac), Gerenciador de Credenciais (Windows), keyutils (Linux).
pub struct CofreDoSistema {
    servico: String,
}

impl CofreDoSistema {
    pub fn new(servico: &str) -> CofreDoSistema {
        CofreDoSistema { servico: servico.to_string() }
    }

    fn entrada(&self) -> Option<keyring::Entry> {
        keyring::Entry::new(&self.servico, "conta-obras").ok()
    }
}

impl Cofre for CofreDoSistema {
    fn ler(&self) -> Option<String> {
        self.entrada()?.get_password().ok()
    }

    fn gravar(&self, texto: Option<&str>) {
        let Some(e) = self.entrada() else { return };
        match texto {
            Some(t) => {
                let _ = e.set_password(t);
            }
            None => {
                let _ = e.delete_credential();
            }
        }
    }
}

/// Um cofre que só vive na memória (testes, e o sistema sem cofre).
#[derive(Default)]
pub struct CofreEmMemoria {
    texto: Mutex<Option<String>>,
}

impl Cofre for CofreEmMemoria {
    fn ler(&self) -> Option<String> {
        self.texto.lock().ok()?.clone()
    }

    fn gravar(&self, texto: Option<&str>) {
        if let Ok(mut t) = self.texto.lock() {
            *t = texto.map(str::to_string);
        }
    }
}
