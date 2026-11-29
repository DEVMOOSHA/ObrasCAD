//! A conta numa thread própria, para a interface nunca travar: a tela lê o [`Painel`] e pede ações.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::{Ajustes, Conta, Erro, RECONFERIR, Situacao, VersaoNova, abrir_no_navegador};

/// O que a tela mostra.
#[derive(Clone, Debug)]
pub struct Painel {
    pub situacao: Situacao,
    /// Esperando o login no navegador, ou conferindo a conta.
    pub ocupado: bool,
    /// A última mensagem de erro (para a tela de bloqueio).
    pub mensagem: Option<String>,
    /// Há versão mais nova no Obras.
    pub versao_nova: Option<VersaoNova>,
}

/// Uma resposta de ferramenta do Obras, entregue a quem pediu.
pub type Resposta = Box<dyn FnOnce(Result<Value, Erro>) + Send>;
/// Um serviço feito com a conta (baixar, enviar), na thread da conta.
pub type Servico = Box<dyn FnOnce(&mut Conta) + Send>;

enum Pedido {
    Entrar,
    Conferir,
    Sair,
    Ferramenta(String, Value, Resposta),
    Executar(Servico),
}

/// A conta do Obras em segundo plano. Clonar dá outro acesso à mesma conta.
#[derive(Clone)]
pub struct EmSegundoPlano {
    painel: Arc<Mutex<Painel>>,
    pedidos: Sender<Pedido>,
    cancelar: Arc<AtomicBool>,
}

impl EmSegundoPlano {
    /// Abre a conta, confere no servidor e passa a reconferir a cada [`RECONFERIR`]. `repintar` é chamado a cada mudança.
    pub fn iniciar(aj: Ajustes, repintar: Box<dyn Fn() + Send>) -> EmSegundoPlano {
        EmSegundoPlano::iniciar_com(Conta::abrir(aj), repintar)
    }

    pub fn iniciar_com(conta: Conta, repintar: Box<dyn Fn() + Send>) -> EmSegundoPlano {
        let painel = Arc::new(Mutex::new(Painel { situacao: conta.situacao(), ocupado: true, mensagem: None, versao_nova: None }));
        let (tx, rx) = channel();
        let cancelar = Arc::new(AtomicBool::new(false));
        let (p, c) = (painel.clone(), cancelar.clone());
        let _ = std::thread::Builder::new().name("conta-obras".into()).spawn(move || laco(conta, rx, p, c, repintar));
        let _ = tx.send(Pedido::Conferir);
        EmSegundoPlano { painel, pedidos: tx, cancelar }
    }

    pub fn painel(&self) -> Painel {
        self.painel.lock().map(|p| p.clone()).unwrap_or_else(|e| e.into_inner().clone())
    }

    pub fn liberado(&self) -> bool {
        self.painel().situacao.liberado()
    }

    /// Abre o navegador para entrar com a conta do Obras.
    pub fn entrar(&self) {
        self.cancelar.store(false, Ordering::Relaxed);
        let _ = self.pedidos.send(Pedido::Entrar);
    }

    /// Para de esperar o login no navegador.
    pub fn cancelar_login(&self) {
        self.cancelar.store(true, Ordering::Relaxed);
    }

    pub fn conferir(&self) {
        let _ = self.pedidos.send(Pedido::Conferir);
    }

    pub fn sair(&self) {
        let _ = self.pedidos.send(Pedido::Sair);
    }

    /// Chama uma ferramenta do MCP do Obras; a resposta chega em `resposta`, na thread da conta.
    pub fn ferramenta(&self, nome: &str, argumentos: Value, resposta: Resposta) {
        let _ = self.pedidos.send(Pedido::Ferramenta(nome.to_string(), argumentos, resposta));
    }

    /// Roda um serviço com a conta (ex.: baixar e abrir um anexo), na thread da conta.
    pub fn executar(&self, servico: Servico) {
        let _ = self.pedidos.send(Pedido::Executar(servico));
    }
}

fn atualizar(p: &Arc<Mutex<Painel>>, repintar: &dyn Fn(), f: impl FnOnce(&mut Painel)) {
    if let Ok(mut painel) = p.lock() {
        f(&mut painel);
    }
    repintar();
}

fn laco(mut conta: Conta, rx: Receiver<Pedido>, p: Arc<Mutex<Painel>>, cancelar: Arc<AtomicBool>, repintar: Box<dyn Fn() + Send>) {
    let mut proxima = Instant::now() + RECONFERIR;
    let mut versao_conferida = false;
    loop {
        let espera = proxima.saturating_duration_since(Instant::now()).max(Duration::from_secs(1));
        let pedido = match rx.recv_timeout(espera) {
            Ok(p) => Some(p),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => None,
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
        };
        match pedido {
            None | Some(Pedido::Conferir) => {
                atualizar(&p, &*repintar, |x| x.ocupado = true);
                let s = conta.conferir();
                let msg = match &s {
                    Situacao::Bloqueado { motivo, .. } => motivo.clone(),
                    _ => None,
                };
                let nova = if s.liberado() && !versao_conferida {
                    versao_conferida = true;
                    conta.versao_nova().ok().flatten()
                } else {
                    None
                };
                atualizar(&p, &*repintar, |x| {
                    x.situacao = s;
                    x.ocupado = false;
                    x.mensagem = msg;
                    if nova.is_some() {
                        x.versao_nova = nova;
                    }
                });
                proxima = Instant::now() + RECONFERIR;
            }
            Some(Pedido::Entrar) => {
                atualizar(&p, &*repintar, |x| {
                    x.ocupado = true;
                    x.mensagem = None;
                });
                let r = conta.entrar(&abrir_no_navegador, &cancelar);
                atualizar(&p, &*repintar, |x| {
                    x.ocupado = false;
                    match r {
                        Ok(s) => {
                            x.mensagem = match &s {
                                Situacao::Bloqueado { motivo, .. } => motivo.clone(),
                                _ => None,
                            };
                            x.situacao = s;
                        }
                        Err(e) => {
                            x.mensagem = Some(format!("Não foi possível entrar: {e}"));
                            x.situacao = conta.situacao();
                        }
                    }
                });
            }
            Some(Pedido::Sair) => {
                conta.sair();
                atualizar(&p, &*repintar, |x| {
                    x.situacao = conta.situacao();
                    x.mensagem = None;
                });
            }
            Some(Pedido::Ferramenta(nome, args, resposta)) => {
                let r = conta.ferramenta(&nome, args);
                if let Err(Erro::SessaoRecusada(m)) = &r {
                    let m = m.clone();
                    atualizar(&p, &*repintar, |x| {
                        x.situacao = conta.situacao();
                        x.mensagem = Some(format!("A sessão do Obras não é mais válida: entre de novo. ({m})"));
                    });
                }
                resposta(r);
                repintar();
            }
            Some(Pedido::Executar(servico)) => {
                servico(&mut conta);
                repintar();
            }
        }
    }
}
