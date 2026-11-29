//! Entrar com a conta do Obras (obras.eng.br) num programa de computador.
//!
//! É o mesmo modelo do InfraObras (`desktop/src/obras.js` no repositório OBRASINFRA):
//!
//! * **Login**: OAuth 2.1 do Obras (o Supabase Auth do sistema), com registro dinâmico do programa, PKCE S256 e o retorno no
//!   próprio computador (`http://127.0.0.1:<porta>/callback`). O navegador abre a tela de login e de autorização do Obras; o
//!   programa só recebe o código e troca pelo token.
//! * **Liberação**: o programa só funciona com uma conta do Obras válida. A conta é conferida no servidor (`quem_sou_eu`) ao abrir,
//!   depois do login e a cada [`RECONFERIR`]; sem internet, vale a última conferência por [`CARENCIA`]. Atrasar o relógio não
//!   estende o prazo.
//! * **Cofre**: o token de renovação e a última conferência ficam no cofre do sistema (Chaveiro no Mac, Gerenciador de
//!   Credenciais no Windows); o token de acesso só na memória.
//! * **MCP**: depois do login, o programa chama as ferramentas do Obras (`POST /api/mcp`, JSON-RPC, `Bearer`) em nome da pessoa,
//!   com a mesma permissão que ela tem na tela.
//!
//! Tudo aqui é bloqueante: a interface roda [`Conta`] numa thread própria ([`EmSegundoPlano`]).

mod cofre;
mod http;
mod pkce;
mod retorno;
mod segundo_plano;

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub use cofre::{Cofre, CofreDoSistema, CofreEmMemoria};
pub use segundo_plano::{EmSegundoPlano, Painel};

/// Sem internet, o programa continua liberado por este tempo depois da última conferência da conta.
pub const CARENCIA: Duration = Duration::from_secs(7 * 24 * 3600);
/// De quanto em quanto tempo a conta é conferida de novo com o programa aberto.
pub const RECONFERIR: Duration = Duration::from_secs(6 * 3600);
/// Quanto tempo o programa espera a pessoa entrar no navegador.
pub const ESPERA_DO_LOGIN: Duration = Duration::from_secs(5 * 60);
/// O endereço do Obras.
pub const SERVIDOR_PADRAO: &str = "https://obras.eng.br";

const ESCOPO: &str = "openid email profile";
const PROTOCOLO_MCP: &str = "2025-06-18";
/// Relógio atrasado de propósito até este tanto ainda é tolerado (fuso, acerto do relógio).
const FOLGA_DO_RELOGIO_MS: i64 = 3600 * 1000;

/// O que identifica o programa para o Obras.
#[derive(Clone, Debug)]
pub struct Ajustes {
    /// O id do programa no Obras: `"obras-cad"`, `"bimobras"` ou `"infraobras"` (é o que `aplicativo_versao` conhece).
    pub app: &'static str,
    /// O nome mostrado ao registrar o programa no Obras e na tela de autorização: `"Obras CAD"`.
    pub nome: &'static str,
    /// A versão do programa, mandada ao MCP (`clientInfo`).
    pub versao: &'static str,
    /// O número do build (o `build-N` do release), se o programa sabe; é ele que [`Conta::versao_nova`] compara.
    pub build: Option<u32>,
    /// O endereço do Obras ([`SERVIDOR_PADRAO`]).
    pub servidor: String,
    /// A porta do retorno do login neste computador. Cada programa tem a sua (InfraObras 53741, Obras CAD 53742, BIMObras 53743).
    pub porta: u16,
    /// A pasta de dados do programa: aqui fica `conta-obras.json` (o id do programa no Obras e a última conta, sem segredo).
    pub pasta: PathBuf,
}

impl Ajustes {
    fn redirecionamento(&self) -> String {
        format!("http://127.0.0.1:{}/callback", self.porta)
    }
}

/// Quem entrou.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Usuario {
    pub nome: String,
    pub email: String,
}

impl Usuario {
    /// "Fulana de Tal · fulana@prefeitura.sc.gov.br", ou só o que houver.
    pub fn rotulo(&self) -> String {
        match (self.nome.trim(), self.email.trim()) {
            ("", e) => e.to_string(),
            (n, "") => n.to_string(),
            (n, e) => format!("{n} · {e}"),
        }
    }
}

/// Se o programa pode ser usado agora.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Situacao {
    Liberado {
        usuario: Option<Usuario>,
        /// Milissegundos desde 1970 da última conferência no servidor.
        conferido_em: i64,
        /// Sem conferir de novo, até quando o programa continua liberado.
        valido_ate: i64,
        /// A última conferência falhou por falta de conexão (vale a anterior, dentro da carência).
        sem_conexao: bool,
    },
    Bloqueado {
        /// Por que está bloqueado, para a tela dizer (nenhum na primeira vez).
        motivo: Option<String>,
        /// A última conta usada neste computador, para a tela lembrar a pessoa.
        ultima_conta: Option<Usuario>,
    },
}

impl Situacao {
    pub fn liberado(&self) -> bool {
        matches!(self, Situacao::Liberado { .. })
    }
}

/// Uma versão mais nova do programa, publicada no Obras.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VersaoNova {
    /// "0.21.0 – 29/11/2026 (build 3)".
    pub versao: String,
    pub build: u32,
    /// A página de download no Obras (abre com a sessão do navegador).
    pub pagina: String,
}

/// O que deu errado, dito para a pessoa.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Erro {
    /// Sem internet, ou o Obras fora do ar: a sessão continua.
    SemConexao(String),
    /// O Obras recusou a conta ou a sessão: é preciso entrar de novo.
    SessaoRecusada(String),
    /// Ainda não entrou com a conta do Obras.
    NaoConectado,
    /// A pessoa cancelou, ou o tempo de espera do login passou.
    Cancelado(String),
    /// A ferramenta do Obras recusou o pedido (regra de negócio): a mensagem é do Obras.
    Recusa(String),
    Outro(String),
}

impl std::fmt::Display for Erro {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Erro::SemConexao(m) => write!(f, "Sem conexão com o Obras agora ({m})."),
            Erro::SessaoRecusada(m) => write!(f, "A sessão do Obras não é mais válida: entre de novo. ({m})"),
            Erro::NaoConectado => write!(f, "Entre com a sua conta do Obras."),
            Erro::Cancelado(m) | Erro::Recusa(m) | Erro::Outro(m) => write!(f, "{m}"),
        }
    }
}

impl std::error::Error for Erro {}

/// O que fica no arquivo da pasta do programa: nada secreto.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Arquivo {
    #[serde(default)]
    servidor: String,
    #[serde(default)]
    client_id: Option<String>,
    #[serde(default)]
    redirecionamento: Option<String>,
    #[serde(default)]
    ultima_conta: Option<Usuario>,
}

/// O que fica no cofre do sistema.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Segredo {
    /// O token de renovação.
    #[serde(default)]
    rt: Option<String>,
    /// A última conferência bem-sucedida da conta.
    #[serde(default)]
    liberacao: Option<Liberacao>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
struct Liberacao {
    em: i64,
    usuario: Option<Usuario>,
}

#[derive(Clone, Debug)]
struct Metadados {
    recurso: String,
    autorizacao: String,
    token: String,
    registro: String,
}

/// A conta do Obras neste programa.
pub struct Conta {
    aj: Ajustes,
    arquivo: Arquivo,
    cofre: Box<dyn Cofre>,
    segredo: Segredo,
    metadados: Option<Metadados>,
    acesso: Option<(String, Instant)>,
    mcp_iniciado: bool,
    proximo_id: u64,
    /// Builds de desenvolvimento: `OBRAS_CONTA_TESTE=1` libera sem conta (nunca nos builds de release).
    teste: bool,
}

/// Agora, em milissegundos desde 1970.
pub fn agora_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// A liberação vale agora? Dentro da carência e sem relógio atrasado além da folga.
fn liberacao_vale(l: &Liberacao, agora: i64) -> bool {
    let carencia = CARENCIA.as_millis() as i64;
    agora - l.em < carencia && agora >= l.em - FOLGA_DO_RELOGIO_MS
}

/// A mensagem de erro do Obras indica sessão recusada (e não falta de internet)?
fn parece_sessao_recusada(msg: &str) -> bool {
    let m = msg.to_lowercase();
    ["expirou", "não conectado", "http 401", "http 403", "não autoriz", "inativ", "bloque", "sessão inválida", "invalid_grant"]
        .iter()
        .any(|p| m.contains(p))
}

impl Conta {
    /// Abre a conta deste programa com o cofre do sistema.
    pub fn abrir(aj: Ajustes) -> Conta {
        let servico = format!("br.eng.obras.{}", aj.app);
        Conta::abrir_com_cofre(aj, Box::new(CofreDoSistema::new(&servico)))
    }

    /// Abre a conta com outro cofre (os testes usam [`CofreEmMemoria`]).
    pub fn abrir_com_cofre(aj: Ajustes, cofre: Box<dyn Cofre>) -> Conta {
        let caminho = aj.pasta.join("conta-obras.json");
        let mut arquivo: Arquivo = std::fs::read_to_string(&caminho).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        // O id do programa vale só para o servidor em que foi registrado.
        if arquivo.servidor != aj.servidor {
            arquivo = Arquivo { servidor: aj.servidor.clone(), ultima_conta: arquivo.ultima_conta, ..Arquivo::default() };
        }
        let segredo = cofre.ler().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        let teste = cfg!(debug_assertions) && std::env::var("OBRAS_CONTA_TESTE").is_ok_and(|v| v == "1");
        Conta { aj, arquivo, cofre, segredo, metadados: None, acesso: None, mcp_iniciado: false, proximo_id: 0, teste }
    }

    pub fn ajustes(&self) -> &Ajustes {
        &self.aj
    }

    fn salvar_arquivo(&self) {
        let _ = std::fs::create_dir_all(&self.aj.pasta);
        if let Ok(t) = serde_json::to_string_pretty(&self.arquivo) {
            let _ = std::fs::write(self.aj.pasta.join("conta-obras.json"), t);
        }
    }

    fn salvar_segredo(&self) {
        if self.segredo.rt.is_none() && self.segredo.liberacao.is_none() {
            self.cofre.gravar(None);
        } else if let Ok(t) = serde_json::to_string(&self.segredo) {
            self.cofre.gravar(Some(&t));
        }
    }

    /// Está conectado (tem token de renovação)?
    pub fn conectado(&self) -> bool {
        self.segredo.rt.is_some()
    }

    /// A situação pelo que está guardado, sem ir ao servidor.
    pub fn situacao(&self) -> Situacao {
        self.situacao_em(agora_ms(), None, false)
    }

    fn situacao_em(&self, agora: i64, motivo: Option<String>, sem_conexao: bool) -> Situacao {
        if self.teste {
            return Situacao::Liberado { usuario: None, conferido_em: agora, valido_ate: agora, sem_conexao: false };
        }
        match (&self.segredo.liberacao, self.conectado()) {
            (Some(l), true) if liberacao_vale(l, agora) => {
                Situacao::Liberado { usuario: l.usuario.clone(), conferido_em: l.em, valido_ate: l.em + CARENCIA.as_millis() as i64, sem_conexao }
            }
            _ => Situacao::Bloqueado {
                motivo,
                ultima_conta: self.segredo.liberacao.as_ref().and_then(|l| l.usuario.clone()).or_else(|| self.arquivo.ultima_conta.clone()),
            },
        }
    }

    /// Confere a conta no Obras (`quem_sou_eu`). Conta recusada bloqueia na hora; sem conexão, vale a última conferência.
    pub fn conferir(&mut self) -> Situacao {
        if self.teste {
            return self.situacao();
        }
        if !self.conectado() {
            self.segredo.liberacao = None;
            self.salvar_segredo();
            return self.situacao_em(agora_ms(), None, false);
        }
        match self.quem_sou_eu() {
            Ok(usuario) => {
                self.arquivo.ultima_conta = Some(usuario.clone());
                self.salvar_arquivo();
                self.segredo.liberacao = Some(Liberacao { em: agora_ms(), usuario: Some(usuario) });
                self.salvar_segredo();
                self.situacao()
            }
            Err(Erro::SemConexao(m)) => {
                let s = self.situacao_em(agora_ms(), None, true);
                if s.liberado() {
                    s
                } else {
                    self.situacao_em(
                        agora_ms(),
                        Some(format!(
                            "Não foi possível conferir a conta no Obras ({m}) e a última conferência tem mais de 7 dias. Conecte-se à internet e tente de novo."
                        )),
                        true,
                    )
                }
            }
            Err(e) => {
                self.esquecer_sessao();
                self.situacao_em(agora_ms(), Some(e.to_string()), false)
            }
        }
    }

    fn esquecer_sessao(&mut self) {
        self.segredo = Segredo::default();
        self.salvar_segredo();
        self.acesso = None;
        self.mcp_iniciado = false;
    }

    /// Sai da conta: esquece o token e a liberação (a última conta fica, só para lembrar o nome na tela).
    pub fn sair(&mut self) {
        self.esquecer_sessao();
    }

    fn metadados(&mut self) -> Result<Metadados, Erro> {
        if let Some(m) = &self.metadados {
            return Ok(m.clone());
        }
        let base = self.aj.servidor.trim_end_matches('/');
        let pr = http::obter_json(&format!("{base}/.well-known/oauth-protected-resource"))?;
        let recurso = pr["resource"].as_str().map(str::to_string).unwrap_or_else(|| format!("{base}/api/mcp"));
        let asv = match http::obter_json(&format!("{base}/.well-known/oauth-authorization-server")) {
            Ok(v) => v,
            Err(_) => {
                let emissor =
                    pr["authorization_servers"][0].as_str().ok_or_else(|| Erro::Outro("O Obras não informou o servidor de login.".into()))?;
                http::obter_json(&format!("{}/.well-known/oauth-authorization-server", emissor.trim_end_matches('/')))?
            }
        };
        let campo = |nome: &str| {
            asv[nome].as_str().map(str::to_string).ok_or_else(|| Erro::Outro(format!("O servidor de login do Obras não informou {nome}.")))
        };
        let m = Metadados {
            recurso,
            autorizacao: campo("authorization_endpoint")?,
            token: campo("token_endpoint")?,
            registro: campo("registration_endpoint")?,
        };
        self.metadados = Some(m.clone());
        Ok(m)
    }

    /// O id deste programa no Obras (registrado na primeira vez).
    fn client_id(&mut self, m: &Metadados) -> Result<String, Erro> {
        let redir = self.aj.redirecionamento();
        if let (Some(id), Some(r)) = (&self.arquivo.client_id, &self.arquivo.redirecionamento)
            && *r == redir
        {
            return Ok(id.clone());
        }
        let corpo = json!({
            "client_name": self.aj.nome,
            "redirect_uris": [redir],
            "grant_types": ["authorization_code", "refresh_token"],
            "response_types": ["code"],
            "token_endpoint_auth_method": "none",
            "scope": ESCOPO,
        });
        let (status, v) = http::enviar_json(&m.registro, &corpo)?;
        let id = v["client_id"].as_str().map(str::to_string);
        match id {
            Some(id) if (200..300).contains(&status) => {
                self.arquivo.client_id = Some(id.clone());
                self.arquivo.redirecionamento = Some(redir);
                self.salvar_arquivo();
                Ok(id)
            }
            _ => Err(Erro::Outro(format!(
                "O Obras recusou o registro do programa: {}",
                v["error_description"].as_str().or(v["error"].as_str()).unwrap_or(&format!("HTTP {status}"))
            ))),
        }
    }

    fn pedir_token(&mut self, campos: &[(&str, &str)]) -> Result<String, Erro> {
        let m = self.metadados()?;
        let (status, v) = http::enviar_formulario(&m.token, campos)?;
        let Some(acesso) = v["access_token"].as_str() else {
            let msg = v["error_description"].as_str().or(v["error"].as_str()).map(str::to_string).unwrap_or(format!("HTTP {status}"));
            return Err(if (400..500).contains(&status) { Erro::SessaoRecusada(msg) } else { Erro::SemConexao(msg) });
        };
        let validade = v["expires_in"].as_u64().unwrap_or(3600).saturating_sub(60);
        self.acesso = Some((acesso.to_string(), Instant::now() + Duration::from_secs(validade)));
        if let Some(rt) = v["refresh_token"].as_str() {
            self.segredo.rt = Some(rt.to_string());
            self.salvar_segredo();
        }
        Ok(acesso.to_string())
    }

    fn token_de_acesso(&mut self) -> Result<String, Erro> {
        if let Some((t, ate)) = &self.acesso
            && Instant::now() < *ate
        {
            return Ok(t.clone());
        }
        let Some(rt) = self.segredo.rt.clone() else { return Err(Erro::NaoConectado) };
        let id = self.arquivo.client_id.clone().ok_or(Erro::NaoConectado)?;
        match self.pedir_token(&[("grant_type", "refresh_token"), ("refresh_token", &rt), ("client_id", &id)]) {
            Err(Erro::SessaoRecusada(m)) => {
                self.esquecer_sessao();
                Err(Erro::SessaoRecusada(m))
            }
            r => r,
        }
    }

    /// O login pelo navegador. `abrir` recebe o endereço da tela de login do Obras (o padrão é o navegador do sistema,
    /// [`abrir_no_navegador`]); `cancelar` interrompe a espera.
    pub fn entrar(&mut self, abrir: &dyn Fn(&str) -> std::io::Result<()>, cancelar: &AtomicBool) -> Result<Situacao, Erro> {
        let m = self.metadados()?;
        let id = self.client_id(&m)?;
        let redir = self.aj.redirecionamento();
        let verificador = pkce::verificador()?;
        let desafio = pkce::desafio(&verificador);
        let estado = pkce::estado()?;
        let escuta = retorno::Escuta::abrir(self.aj.porta)?;
        let endereco = pkce::endereco_de_autorizacao(&m.autorizacao, &id, &redir, &desafio, &estado, ESCOPO, &m.recurso)?;
        abrir(&endereco).map_err(|e| Erro::Outro(format!("Não foi possível abrir o navegador: {e}")))?;
        let codigo = escuta.esperar(&estado, self.aj.nome, ESPERA_DO_LOGIN, cancelar)?;
        self.pedir_token(&[
            ("grant_type", "authorization_code"),
            ("code", &codigo),
            ("redirect_uri", &redir),
            ("client_id", &id),
            ("code_verifier", &verificador),
        ])?;
        self.mcp_iniciado = false;
        Ok(self.conferir())
    }

    fn rpc(&mut self, metodo: &str, params: Value, de_novo: bool) -> Result<Value, Erro> {
        let token = self.token_de_acesso()?;
        self.proximo_id += 1;
        let corpo = json!({ "jsonrpc": "2.0", "id": self.proximo_id, "method": metodo, "params": params });
        let url = format!("{}/api/mcp", self.aj.servidor.trim_end_matches('/'));
        let (status, texto) = http::mcp(&url, &token, PROTOCOLO_MCP, &corpo)?;
        if status == 401 && !de_novo {
            self.acesso = None;
            return self.rpc(metodo, params, true);
        }
        let v = http::ler_resposta_mcp(&texto)
            .ok_or_else(|| Erro::Outro(format!("O Obras respondeu HTTP {status}: {}", texto.chars().take(200).collect::<String>())))?;
        if status == 401 || status == 403 {
            return Err(Erro::SessaoRecusada(format!("HTTP {status}")));
        }
        if let Some(e) = v.get("error") {
            return Err(Erro::Outro(e["message"].as_str().map(str::to_string).unwrap_or_else(|| e.to_string())));
        }
        Ok(v["result"].clone())
    }

    /// Chama uma ferramenta do MCP do Obras e devolve o JSON da resposta. Recusa do Obras vira [`Erro::Recusa`] com a mensagem dele.
    pub fn ferramenta(&mut self, nome: &str, argumentos: Value) -> Result<Value, Erro> {
        if !self.mcp_iniciado {
            let info =
                json!({ "protocolVersion": PROTOCOLO_MCP, "capabilities": {}, "clientInfo": { "name": self.aj.nome, "version": self.aj.versao } });
            match self.rpc("initialize", info, false) {
                Ok(_) => self.mcp_iniciado = true,
                Err(e @ (Erro::NaoConectado | Erro::SessaoRecusada(_) | Erro::SemConexao(_))) => return Err(e),
                Err(_) => {}
            }
        }
        let r = self.rpc("tools/call", json!({ "name": nome, "arguments": argumentos }), false)?;
        let texto: String = r["content"]
            .as_array()
            .map(|partes| partes.iter().filter(|p| p["type"] == "text").filter_map(|p| p["text"].as_str()).collect::<Vec<_>>().join("\n"))
            .unwrap_or_default();
        let dado = serde_json::from_str::<Value>(&texto).unwrap_or(Value::String(texto.clone()));
        if r["isError"].as_bool() == Some(true) {
            let msg = match &dado {
                Value::String(s) => s.clone(),
                v => v["erro"].as_str().map(str::to_string).unwrap_or_else(|| v.to_string()),
            };
            return Err(if parece_sessao_recusada(&msg) { Erro::SessaoRecusada(msg) } else { Erro::Recusa(msg) });
        }
        Ok(dado)
    }

    fn quem_sou_eu(&mut self) -> Result<Usuario, Erro> {
        let eu = self.ferramenta("quem_sou_eu", json!({}))?;
        let texto = |v: &Value| v.as_str().unwrap_or_default().to_string();
        let nome = texto(&eu["usuario"]["nome"]);
        let email = {
            let e = texto(&eu["email"]);
            if e.is_empty() { texto(&eu["usuario"]["email"]) } else { e }
        };
        if eu["usuario"].is_null() {
            return Err(Erro::SessaoRecusada("esta conta não é de usuário do Obras".into()));
        }
        Ok(Usuario { nome, email })
    }

    /// Há versão mais nova deste programa no Obras? Pergunta ao Obras (`aplicativo_versao`), sem token do GitHub.
    pub fn versao_nova(&mut self) -> Result<Option<VersaoNova>, Erro> {
        let v = self.ferramenta("aplicativo_versao", json!({ "aplicativo": self.aj.app }))?;
        let (Some(build), Some(atual)) = (v["build"].as_u64(), self.aj.build) else { return Ok(None) };
        if v["disponivel"].as_bool() != Some(true) || build <= u64::from(atual) {
            return Ok(None);
        }
        Ok(Some(VersaoNova {
            versao: v["versao"].as_str().unwrap_or_default().to_string(),
            build: u32::try_from(build).unwrap_or(u32::MAX),
            pagina: v["pagina"].as_str().unwrap_or_default().to_string(),
        }))
    }
}

/// Um anexo da obra, baixado.
#[derive(Clone, Debug)]
pub struct Anexo {
    pub documento_id: i64,
    pub nome: String,
    pub bytes: Vec<u8>,
}

/// O documento que o envio criou na obra.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Enviado {
    pub documento_id: Option<i64>,
    pub nome: String,
    /// A aba Documentos da obra, no Obras.
    pub link: String,
}

impl Conta {
    /// Baixa um anexo da obra (`arquivo_baixar` + o link assinado de 5 minutos).
    pub fn baixar_anexo(&mut self, obra_id: i64, documento_id: i64) -> Result<Anexo, Erro> {
        let v = self.ferramenta("arquivo_baixar", json!({ "obraId": obra_id, "documentoId": documento_id }))?;
        let url = v["url"].as_str().ok_or_else(|| Erro::Outro("O Obras não devolveu o link do arquivo.".into()))?;
        let bytes = http::baixar(url)?;
        Ok(Anexo { documento_id, nome: v["nome"].as_str().unwrap_or("arquivo").to_string(), bytes })
    }

    /// Grava um arquivo nos documentos da obra (`arquivo_preparar_envio` → PUT → `arquivo_registrar`). Com `revisao_de`, vira
    /// revisão daquele documento.
    pub fn enviar_arquivo(
        &mut self,
        obra_id: i64,
        nome: &str,
        bytes: &[u8],
        revisao_de: Option<i64>,
        categoria: Option<&str>,
        descricao: Option<&str>,
    ) -> Result<Enviado, Erro> {
        let prep = self.ferramenta("arquivo_preparar_envio", json!({ "obraId": obra_id, "nomeArquivo": nome, "tamanhoBytes": bytes.len() }))?;
        let (Some(caminho), Some(url)) = (prep["caminho"].as_str(), prep["url"].as_str()) else {
            return Err(Erro::Outro("O Obras não devolveu o link de envio.".into()));
        };
        let tipo = prep["cabecalhos"]["content-type"].as_str().unwrap_or("application/octet-stream");
        http::enviar_bytes(url, tipo, bytes)?;
        let mut args = json!({ "obraId": obra_id, "caminho": caminho, "nomeArquivo": nome, "tamanhoBytes": bytes.len() });
        if let Some(r) = revisao_de {
            args["revisaoDe"] = json!(r);
        }
        if let Some(c) = categoria {
            args["categoria"] = json!(c);
        }
        if let Some(d) = descricao {
            args["descricao"] = json!(d);
        }
        let reg = self.ferramenta("arquivo_registrar", args)?;
        Ok(Enviado {
            documento_id: reg["documentoId"].as_i64(),
            nome: reg["nome"].as_str().unwrap_or(nome).to_string(),
            link: reg["link"].as_str().unwrap_or_default().to_string(),
        })
    }
}

/// Abre um endereço no navegador do sistema.
///
/// Só nos builds de desenvolvimento: com `OBRAS_NAVEGADOR=<programa>`, o endereço vai para esse programa em vez do navegador
/// (os testes automáticos usam um script que faz o papel do navegador, sem abrir o navegador de ninguém).
pub fn abrir_no_navegador(url: &str) -> std::io::Result<()> {
    if cfg!(debug_assertions)
        && let Ok(programa) = std::env::var("OBRAS_NAVEGADOR")
        && !programa.trim().is_empty()
    {
        let mut partes = programa.split_whitespace();
        let mut cmd = std::process::Command::new(partes.next().unwrap_or("node"));
        cmd.args(partes).arg(url);
        return cmd.spawn().map(|_| ());
    }
    webbrowser::open(url)
}

/// O endereço do Obras: [`SERVIDOR_PADRAO`]; nos builds de desenvolvimento, `OBRAS_SERVIDOR` troca (o Obras local, nos testes).
pub fn servidor() -> String {
    if cfg!(debug_assertions)
        && let Ok(s) = std::env::var("OBRAS_SERVIDOR")
        && !s.trim().is_empty()
    {
        return s.trim().trim_end_matches('/').to_string();
    }
    SERVIDOR_PADRAO.to_string()
}

/// O número do build gravado pelo CI na compilação (`OBRAS_BUILD`, o `github.run_number`); `None` num build local.
pub fn build_da_compilacao(valor: Option<&str>) -> Option<u32> {
    valor.and_then(|v| v.trim().parse().ok())
}

#[cfg(test)]
mod testes {
    use super::*;

    fn ajustes(pasta: &std::path::Path) -> Ajustes {
        Ajustes {
            app: "obras-cad",
            nome: "Obras CAD",
            versao: "0.0.0",
            build: Some(3),
            servidor: "http://127.0.0.1:9".into(),
            porta: 53999,
            pasta: pasta.to_path_buf(),
        }
    }

    fn pasta_temporaria(nome: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("obras-conta-teste-{nome}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        p
    }

    #[test]
    fn liberacao_dentro_da_carencia_e_relogio_atrasado() {
        let l = Liberacao { em: 1_000_000_000_000, usuario: None };
        let dia = 24 * 3600 * 1000;
        assert!(liberacao_vale(&l, l.em + dia));
        assert!(liberacao_vale(&l, l.em + 7 * dia - 1));
        assert!(!liberacao_vale(&l, l.em + 7 * dia));
        // atrasar o relógio além da folga não estende o prazo
        assert!(liberacao_vale(&l, l.em - 30 * 60 * 1000));
        assert!(!liberacao_vale(&l, l.em - 2 * 3600 * 1000));
    }

    #[test]
    fn sem_conta_comeca_bloqueado_e_lembra_a_ultima_conta() {
        let pasta = pasta_temporaria("bloqueado");
        let conta = Conta::abrir_com_cofre(ajustes(&pasta), Box::new(CofreEmMemoria::default()));
        assert_eq!(conta.situacao(), Situacao::Bloqueado { motivo: None, ultima_conta: None });

        let cofre = CofreEmMemoria::default();
        let agora = agora_ms();
        let segredo = Segredo {
            rt: Some("rt".into()),
            liberacao: Some(Liberacao { em: agora - 1000, usuario: Some(Usuario { nome: "ZZ".into(), email: "zz@teste".into() }) }),
        };
        cofre.gravar(Some(&serde_json::to_string(&segredo).unwrap_or_default()));
        let mut conta = Conta::abrir_com_cofre(ajustes(&pasta), Box::new(cofre));
        assert!(conta.situacao().liberado());
        conta.sair();
        assert_eq!(conta.situacao(), Situacao::Bloqueado { motivo: None, ultima_conta: None }, "sair esquece a liberação e o token");
        let _ = std::fs::remove_dir_all(&pasta);
    }

    #[test]
    fn sem_conexao_mantem_a_liberacao_dentro_da_carencia() {
        let pasta = pasta_temporaria("offline");
        let cofre = CofreEmMemoria::default();
        let segredo = Segredo { rt: Some("rt".into()), liberacao: Some(Liberacao { em: agora_ms() - 3600 * 1000, usuario: None }) };
        cofre.gravar(Some(&serde_json::to_string(&segredo).unwrap_or_default()));
        let aj = ajustes(&pasta);
        let arquivo = Arquivo {
            servidor: aj.servidor.clone(),
            client_id: Some("id".into()),
            redirecionamento: Some(aj.redirecionamento()),
            ultima_conta: None,
        };
        let _ = std::fs::create_dir_all(&pasta);
        let _ = std::fs::write(pasta.join("conta-obras.json"), serde_json::to_string(&arquivo).unwrap_or_default());
        let mut conta = Conta::abrir_com_cofre(ajustes(&pasta), Box::new(cofre));
        // o servidor 127.0.0.1:9 não responde: é falta de conexão, não recusa
        let s = conta.conferir();
        assert!(matches!(s, Situacao::Liberado { sem_conexao: true, .. }), "{s:?}");
        assert!(conta.conectado());
        let _ = std::fs::remove_dir_all(&pasta);
    }

    #[test]
    fn mensagens_de_sessao_recusada() {
        assert!(parece_sessao_recusada("Sessão inválida — reconecte o MCP."));
        assert!(parece_sessao_recusada("HTTP 401"));
        assert!(!parece_sessao_recusada("Obra não encontrada (ou sem acesso)."));
    }

    #[test]
    fn rotulo_do_usuario() {
        assert_eq!(Usuario { nome: "Ana".into(), email: "ana@x".into() }.rotulo(), "Ana · ana@x");
        assert_eq!(Usuario { nome: String::new(), email: "ana@x".into() }.rotulo(), "ana@x");
    }
}
