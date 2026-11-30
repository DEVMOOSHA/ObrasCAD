//! As conexões abertas do canal de controle: o servidor (no app desktop) registra cada uma e diz a
//! que sessão ela pertence; o painel conta os agentes ligados e fecha as de um agente desligado.

use std::sync::{Arc, Mutex};

/// O que fecha a conexão por fora (o servidor passa um que desliga o socket).
pub type Fechar = Box<dyn Fn() + Send>;

struct Aberta {
    numero: u64,
    sessao: Option<String>,
    fechar: Fechar,
}

#[derive(Default)]
struct Registro {
    proxima: u64,
    abertas: Vec<Aberta>,
    /// Alguma conexão já foi registrada: sem servidor (web, testes) não dá para saber quem saiu.
    usado: bool,
}

/// O registro, compartilhado entre o app e as threads do servidor.
#[derive(Clone, Default)]
pub struct Conexoes(Arc<Mutex<Registro>>);

impl Conexoes {
    fn com<T>(&self, f: impl FnOnce(&mut Registro) -> T) -> Option<T> {
        self.0.lock().ok().map(|mut r| f(&mut r))
    }

    /// Registra uma conexão nova; ela sai do registro quando o [`Conexao`] devolvido acaba.
    pub fn abrir(&self, fechar: Fechar) -> Conexao {
        let numero = self
            .com(|r| {
                r.proxima += 1;
                r.usado = true;
                let numero = r.proxima;
                r.abertas.push(Aberta { numero, sessao: None, fechar });
                numero
            })
            .unwrap_or(0);
        Conexao { numero, conexoes: self.clone() }
    }

    /// A sessão tem alguma conexão aberta.
    pub fn sessao_ligada(&self, sessao: &str) -> bool {
        self.com(|r| r.abertas.iter().any(|a| a.sessao.as_deref() == Some(sessao))).unwrap_or(false)
    }

    /// Alguma conexão já passou pelo registro (há um servidor de verdade).
    pub fn alguma_registrada(&self) -> bool {
        self.com(|r| r.usado).unwrap_or(false)
    }

    /// Fecha as conexões abertas da sessão (Desligar este agente).
    pub fn fechar_sessao(&self, sessao: &str) {
        self.com(|r| {
            for a in r.abertas.iter().filter(|a| a.sessao.as_deref() == Some(sessao)) {
                (a.fechar)();
            }
        });
    }
}

/// Uma conexão registrada; sai do registro quando acaba.
pub struct Conexao {
    numero: u64,
    conexoes: Conexoes,
}

impl Conexao {
    /// O número da conexão (1, 2…), que dá o nome de quem não diz quem é ("Conexão 3").
    pub fn numero(&self) -> u64 {
        self.numero
    }

    /// A conexão pertence à sessão `sessao` (o primeiro pedido diz; um pedido depois pode mudar).
    pub fn associar(&self, sessao: &str) {
        let numero = self.numero;
        self.conexoes.com(|r| {
            if let Some(a) = r.abertas.iter_mut().find(|a| a.numero == numero)
                && a.sessao.as_deref() != Some(sessao)
            {
                a.sessao = Some(sessao.to_string());
            }
        });
    }
}

impl Drop for Conexao {
    fn drop(&mut self) {
        let numero = self.numero;
        self.conexoes.com(|r| r.abertas.retain(|a| a.numero != numero));
    }
}
