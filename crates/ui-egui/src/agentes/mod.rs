//! Obras CAD: vários agentes ligados ao mesmo app, cada um no seu desenho, e o que eles fazem
//! visível na tela.
//!
//! Cada pedido do canal de controle chega com a sessão que o mandou ([`Identidade`]: a ponte MCP
//! manda o nome do cliente MCP; uma conexão que não diz quem é vira "Conexão N"). Antes de cada
//! pedido entram o desenho e a linha de comando da sessão; depois voltam os do usuário, que
//! continua na aba dele ([`despacho`]). Uma sessão fica com o desenho que ela abriu, criou ou
//! escolheu; sem escolha, age na aba da frente, como antes.
//!
//! Na tela ([`tela`]): o painel Agentes (as sessões, o histórico em português, Pausar, Seguir e
//! Desligar), o selo na aba em que um agente trabalha, o realce do que ele acabou de fazer e "N
//! agentes ligados" na barra de status. Tudo que o painel faz também é comando (`ui.agentes.*`).

mod conexoes;
mod despacho;
mod resumo;
mod tela;
#[cfg(test)]
mod tests;

use std::collections::VecDeque;

use cadcraft_doc::Handle;
use cadcraft_engine::contexto_agente::ContextoComando;
use serde_json::Value;

use crate::control::ControlRequest;

pub use conexoes::{Conexao, Conexoes};
pub use despacho::{documentos, executar, liberados, reter, route};
pub use tela::{painel, realce, selo_da_aba, status};

/// Quantas ações cada sessão guarda no histórico.
const HISTORICO: usize = 200;
/// Uma sessão que mandou um pedido há menos que isto está "trabalhando".
const TRABALHANDO_MS: f64 = 4_000.0;
/// Um erro fica em destaque na situação da sessão por este tempo.
const ERRO_MS: f64 = 15_000.0;

/// Quem mandou um pedido: o id da sessão (o mesmo em todas as conexões dela) e o nome a mostrar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Identidade {
    pub id: String,
    pub nome: String,
    /// O cliente disse quem é (a ponte MCP diz); `false` na conexão que não disse.
    pub declarada: bool,
}

impl Identidade {
    /// A conexão `numero` que não disse quem é.
    pub fn da_conexao(numero: u64) -> Self {
        Self { id: format!("conexao-{numero}"), nome: format!("Conexão {numero}"), declarada: false }
    }

    /// A sessão que o pedido declarou (`{"id": …, "name": …}`), limpa e curta; sem ela, a da
    /// conexão `numero`.
    pub fn do_pedido(sessao: Option<&Value>, numero: u64) -> Self {
        let limpo = |v: Option<&Value>, max: usize| {
            v.and_then(Value::as_str)
                .map(|s| s.chars().filter(|c| !c.is_control()).take(max).collect::<String>().trim().to_string())
                .filter(|s| !s.is_empty())
        };
        let id = limpo(sessao.and_then(|s| s.get("id")), 96);
        let nome = limpo(sessao.and_then(|s| s.get("name")), 48);
        match id {
            Some(id) => Self { nome: nome.unwrap_or_else(|| "Agente".into()), id, declarada: true },
            None => Self::da_conexao(numero),
        }
    }
}

/// O que se vê de uma sessão agora.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Situacao {
    Trabalhando,
    Ocioso,
    Erro,
    Pausado,
    Desligado,
    /// A conexão fechou (o agente saiu); o histórico fica.
    Saiu,
}

impl Situacao {
    pub fn texto(self) -> &'static str {
        match self {
            Self::Trabalhando => "trabalhando",
            Self::Ocioso => "ocioso",
            Self::Erro => "erro",
            Self::Pausado => "pausado",
            Self::Desligado => "desligado",
            Self::Saiu => "saiu",
        }
    }
}

/// Uma ação de um agente, para o histórico e o realce.
#[derive(Clone, Debug)]
pub struct Acao {
    /// Número da ação na sessão (o painel e `ui.agentes.mostrar` a chamam por ele).
    pub numero: u64,
    /// Quando ([`crate::now_ms`]).
    pub em: f64,
    /// Hora de Brasília, `HH:MM:SS`.
    pub hora: String,
    /// O comando ou método, como o agente mandou ("line 0,0 10,0", "abrir planta.dxf").
    pub rotulo: String,
    /// O que mudou, em português simples.
    pub resumo: String,
    pub erro: bool,
    /// O desenho em que agiu (`uid`).
    pub desenho: Option<u64>,
    /// Os objetos que criou ou mudou.
    pub objetos: Vec<Handle>,
}

/// Uma sessão de controle (um agente).
pub struct SessaoAgente {
    pub id: String,
    pub nome: String,
    /// Número curto, na ordem em que as sessões apareceram (#1, #2…), que também escolhe a cor.
    pub numero: u32,
    /// O desenho próprio da sessão (`uid`): o que ela abriu, criou ou escolheu. `None`: a aba da frente.
    pub desenho: Option<u64>,
    /// O desenho do último pedido (o comando que ficou esperando resposta pertence a ele).
    pub ultimo_desenho: Option<u64>,
    contexto: ContextoComando,
    pub pausado: bool,
    pub desligado: bool,
    /// Os pedidos que chegaram com a sessão pausada, com a hora em que chegaram.
    retidos: VecDeque<(ControlRequest, f64)>,
    pub historico: VecDeque<Acao>,
    proxima_acao: u64,
    pub ultima_atividade: Option<f64>,
}

impl SessaoAgente {
    fn nova(id: &Identidade, numero: u32) -> Self {
        Self {
            id: id.id.clone(),
            nome: id.nome.clone(),
            numero,
            desenho: None,
            ultimo_desenho: None,
            contexto: ContextoComando::default(),
            pausado: false,
            desligado: false,
            retidos: VecDeque::new(),
            historico: VecDeque::new(),
            proxima_acao: 1,
            ultima_atividade: None,
        }
    }

    /// "Claude Code #2".
    pub fn rotulo(&self) -> String {
        format!("{} #{}", self.nome, self.numero)
    }

    /// Quantos pedidos esperam a sessão ser solta.
    pub fn esperando(&self) -> usize {
        self.retidos.len()
    }

    /// O comando que a sessão deixou esperando resposta.
    pub fn comando_em_andamento(&self) -> Option<&str> {
        self.contexto.comando()
    }

    fn registrar(&mut self, mut acao: Acao) {
        acao.numero = self.proxima_acao;
        self.proxima_acao += 1;
        self.historico.push_front(acao);
        self.historico.truncate(HISTORICO);
    }
}

/// As sessões ligadas ao app.
pub struct Agentes {
    /// As conexões abertas do canal de controle (o servidor as registra; o painel desliga por aqui).
    pub conexoes: Conexoes,
    sessoes: Vec<SessaoAgente>,
    /// A sessão que a vista do usuário acompanha ("Seguir").
    pub seguindo: Option<String>,
    /// Quanto um pedido de agente pausado espera antes de voltar "pausado pelo usuário".
    pub espera_pausado_ms: f64,
}

impl Default for Agentes {
    fn default() -> Self {
        Self { conexoes: Conexoes::default(), sessoes: Vec::new(), seguindo: None, espera_pausado_ms: despacho::ESPERA_PAUSADO_MS }
    }
}

impl Agentes {
    pub fn sessoes(&self) -> &[SessaoAgente] {
        &self.sessoes
    }

    pub fn sessao(&self, id: &str) -> Option<&SessaoAgente> {
        self.sessoes.iter().find(|s| s.id == id)
    }

    fn indice(&self, id: &str) -> Option<usize> {
        self.sessoes.iter().position(|s| s.id == id)
    }

    fn sessao_mut(&mut self, id: &str) -> Option<&mut SessaoAgente> {
        self.sessoes.iter_mut().find(|s| s.id == id)
    }

    /// O índice da sessão de `id`, criada na primeira vez (o nome mais recente vale).
    fn garantir(&mut self, id: &Identidade) -> usize {
        if let Some(i) = self.sessoes.iter().position(|s| s.id == id.id) {
            if let Some(s) = self.sessoes.get_mut(i) {
                s.nome.clone_from(&id.nome);
            }
            return i;
        }
        let numero = self.sessoes.iter().map(|s| s.numero).max().unwrap_or(0) + 1;
        self.sessoes.push(SessaoAgente::nova(id, numero));
        self.sessoes.len() - 1
    }

    /// A sessão tem uma conexão aberta agora.
    pub fn ligada(&self, s: &SessaoAgente) -> bool {
        !s.desligado && self.conexoes.sessao_ligada(&s.id)
    }

    /// Quantos agentes estão ligados.
    pub fn ligados(&self) -> usize {
        self.sessoes.iter().filter(|s| self.ligada(s)).count()
    }

    pub fn situacao(&self, s: &SessaoAgente, agora: f64) -> Situacao {
        if s.desligado {
            return Situacao::Desligado;
        }
        if s.pausado {
            return Situacao::Pausado;
        }
        let recente = |ms: f64| s.ultima_atividade.is_some_and(|t| agora - t < ms);
        if s.historico.front().is_some_and(|a| a.erro) && recente(ERRO_MS) {
            return Situacao::Erro;
        }
        if recente(TRABALHANDO_MS) {
            return Situacao::Trabalhando;
        }
        if self.conexoes.alguma_registrada() && !self.ligada(s) {
            return Situacao::Saiu;
        }
        Situacao::Ocioso
    }

    /// As sessões que trabalham agora no desenho `uid`.
    pub fn trabalhando_em(&self, uid: u64, agora: f64) -> Vec<&SessaoAgente> {
        self.sessoes
            .iter()
            .filter(|s| s.ultimo_desenho == Some(uid) || s.desenho == Some(uid))
            .filter(|s| matches!(self.situacao(s, agora), Situacao::Trabalhando | Situacao::Erro))
            .collect()
    }
}

/// A cor de cada agente, pelo número: tons que se leem sobre o desenho escuro e o claro.
pub fn cor(numero: u32) -> egui::Color32 {
    const CORES: [egui::Color32; 8] = [
        egui::Color32::from_rgb(0xF2, 0x8C, 0x28),
        egui::Color32::from_rgb(0x2E, 0xB8, 0x72),
        egui::Color32::from_rgb(0xD9, 0x46, 0xC8),
        egui::Color32::from_rgb(0x3D, 0x9B, 0xF0),
        egui::Color32::from_rgb(0xE8, 0x4A, 0x4A),
        egui::Color32::from_rgb(0xC7, 0xB8, 0x1E),
        egui::Color32::from_rgb(0x8E, 0x6B, 0xF2),
        egui::Color32::from_rgb(0x1F, 0xB5, 0xB5),
    ];
    CORES[(numero.saturating_sub(1) as usize) % CORES.len()]
}

/// A hora de Brasília (UTC−3, sem horário de verão desde 2019), `HH:MM:SS`.
fn hora_agora() -> String {
    let segundos = web_time::SystemTime::now().duration_since(web_time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let local = segundos.saturating_sub(3 * 3600) % 86_400;
    format!("{:02}:{:02}:{:02}", local / 3600, (local % 3600) / 60, local % 60)
}
