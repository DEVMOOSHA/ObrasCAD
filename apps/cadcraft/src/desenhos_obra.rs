//! Obras CAD: os desenhos da obra no app desktop (menu Obras), pela conta do Obras (crate `obras-conta`).
//!
//! * **Abrir desenho do Obras…**: busca a obra, lista os DXF e DWG dela e abre o escolhido como aba nova. A aba guarda a
//!   origem ([`Origem`]: a obra e o documento) e o título mostra a obra.
//! * **Salvar revisão no Obras**: grava o desenho no formato do original e o envia como REVISÃO do documento original
//!   (o Obras dá o nome "… — rev. Obras CAD <data>"; o original não muda). A segunda revisão também aponta para o
//!   original, porque a origem da aba não muda.
//! * **Levar camadas para o levantamento…**: mede o desenho como o navegador mede ([`crate::levantamento`]), mostra a
//!   tabela por camada e envia as camadas ligadas a serviços ao levantamento da obra (`levantamento_cad_enviar`).
//!
//! Tudo que fala com o Obras roda na thread da conta ([`EmSegundoPlano`]); as respostas chegam por um canal e são lidas a
//! cada quadro, sem travar a interface. A mensagem de erro do Obras aparece como ele a escreveu.

use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{Receiver, Sender, channel};

use cadcraft_ui_egui::CadApp;
use cadcraft_ui_egui::brand::PedidoObras;
use egui::{RichText, vec2};
use obras_conta::{EmSegundoPlano, Enviado};
use serde_json::{Value, json};

use crate::levantamento::{self, MedidaDaCamada, UnidadeDoDesenho, UnidadeDoServico};

/// De onde veio o desenho de uma aba.
#[derive(Clone, Debug, PartialEq)]
pub struct Origem {
    pub obra_id: i64,
    /// O número da obra ("12/2026").
    pub numero: String,
    pub descricao: String,
    /// O documento ORIGINAL: toda revisão aponta para ele.
    pub documento_id: i64,
    /// O nome do arquivo original ("planta.dxf").
    pub nome: String,
}

impl Origem {
    /// O título da aba: a obra primeiro (a aba corta o fim de um nome comprido) e o arquivo.
    pub fn titulo(&self) -> String {
        format!("Obra {} · {}", self.numero, self.nome)
    }

    /// O formato do original, para a revisão sair igual: "dwg" ou "dxf".
    fn formato(&self) -> &'static str {
        if self.nome.to_lowercase().ends_with(".dwg") { "dwg" } else { "dxf" }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Obra {
    id: i64,
    numero: String,
    descricao: String,
    municipio: String,
}

impl Obra {
    fn rotulo(&self) -> String {
        let mut r = format!("Obra {} — {}", self.numero, self.descricao);
        if !self.municipio.is_empty() {
            r.push_str(&format!(" ({})", self.municipio));
        }
        r
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Documento {
    id: i64,
    nome: String,
    tamanho: Option<u64>,
    criado_em: String,
}

impl Documento {
    fn rotulo(&self) -> String {
        let mut r = self.nome.clone();
        if let Some(b) = self.tamanho {
            r.push_str(&format!("   ({} KB", b.div_ceil(1024)));
            if let Some(dia) = self.criado_em.get(..10) {
                r.push_str(&format!(", {dia}"));
            }
            r.push(')');
        }
        r
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Servico {
    servico: String,
    unidade: String,
    area: String,
}

/// O que volta da thread da conta.
enum Chegada {
    Obras(Result<Vec<Obra>, String>),
    Documentos(i64, Result<Vec<Documento>, String>),
    Baixado(Origem, Result<Vec<u8>, String>),
    Revisao(u64, Result<Enviado, String>),
    Servicos(Result<Vec<Servico>, String>),
    Levantamento(Result<Value, String>),
}

/// O diálogo de abrir.
#[derive(Default)]
struct Abrir {
    busca: String,
    /// `None`: carregando.
    obras: Option<Result<Vec<Obra>, String>>,
    obra: Option<Obra>,
    documentos: Option<Result<Vec<Documento>, String>>,
    documento: Option<i64>,
    baixando: bool,
    erro: Option<String>,
}

/// A janela da revisão: salvando, salva (com o nome e o link) ou o erro.
enum Revisao {
    Salvando(String),
    Salva(Enviado),
    Erro(String),
}

/// Uma camada ligada a um serviço.
#[derive(Clone, Debug)]
struct Ligacao {
    servico: String,
    unidade: UnidadeDoServico,
    area: String,
}

/// O diálogo de levar ao levantamento.
struct Levantamento {
    origem: Origem,
    /// O documento a que o levantamento fica preso: a última revisão salva desta aba, ou o original.
    documento_id: i64,
    /// O desenho tem alterações que não foram salvas no Obras.
    alterado: bool,
    medidas: Vec<MedidaDaCamada>,
    ligacoes: Vec<Ligacao>,
    unidade: UnidadeDoDesenho,
    servicos: Vec<Servico>,
    enviando: bool,
    /// O resumo ("Rev.3 — CAD, 1 linha") e o link; ou o erro.
    resultado: Option<Result<(String, String), String>>,
}

pub struct DesenhosDaObra {
    conta: EmSegundoPlano,
    tx: Sender<Chegada>,
    rx: Receiver<Chegada>,
    /// A origem de cada aba que veio do Obras, pelo `uid` do documento no motor.
    origens: HashMap<u64, Origem>,
    /// A última revisão salva no Obras de cada aba (o documento novo).
    revisoes: HashMap<u64, i64>,
    abrir: Option<Abrir>,
    revisao: Option<Revisao>,
    levantamento: Option<Levantamento>,
}

fn texto(v: &Value, campo: &str) -> String {
    match v.get(campo) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

fn obras_da_resposta(v: &Value) -> Vec<Obra> {
    v.get("obras")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|o| {
            Some(Obra { id: o.get("id")?.as_i64()?, numero: texto(o, "numero"), descricao: texto(o, "descricao"), municipio: texto(o, "municipio") })
        })
        .collect()
}

/// Os DXF e DWG anexados à obra (só os anexos têm `documentoId`).
fn desenhos_da_resposta(v: &Value) -> Vec<Documento> {
    v.get("documentos")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|d| {
            let nome = texto(d, "nome");
            let minusculo = nome.to_lowercase();
            (minusculo.ends_with(".dxf") || minusculo.ends_with(".dwg")).then_some(())?;
            Some(Documento {
                id: d.get("documentoId")?.as_i64()?,
                nome,
                tamanho: d.get("tamanhoBytes").and_then(Value::as_u64),
                criado_em: texto(d, "criadoEm"),
            })
        })
        .collect()
}

fn servicos_da_resposta(v: &Value) -> Vec<Servico> {
    v.get("servicos")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|s| Servico { servico: texto(s, "servico"), unidade: texto(s, "unidade"), area: texto(s, "area") })
        .filter(|s| !s.servico.trim().is_empty())
        .collect()
}

/// "Rev.3 — CAD, 1 linha" pela resposta do `levantamento_cad_enviar`.
fn resumo_do_levantamento(v: &Value) -> String {
    let linhas = v.get("linhas").and_then(Value::as_u64).unwrap_or(0);
    let rotulo = v.get("rotulo").and_then(Value::as_str).map_or_else(|| format!("Rev.{}", texto(v, "revisao")), str::to_string);
    let mut r = format!("{rotulo}, {linhas} linha{}", if linhas == 1 { "" } else { "s" });
    if let Some(aviso) = v.get("aviso").and_then(Value::as_str).filter(|a| !a.trim().is_empty()) {
        r.push_str(&format!(" ({aviso})"));
    }
    r
}

/// As ligações de `ligacoes` às camadas de `medidas`, como o Obras as recebe (só as que têm serviço).
fn ligacoes_para_o_obras(medidas: &[MedidaDaCamada], ligacoes: &[Ligacao]) -> Vec<Value> {
    medidas
        .iter()
        .zip(ligacoes)
        .filter(|(_, l)| !l.servico.trim().is_empty())
        .map(|(m, l)| json!({ "camada": m.camada, "servico": l.servico.trim(), "unidade": l.unidade.codigo(), "area": l.area.trim() }))
        .collect()
}

impl DesenhosDaObra {
    pub fn new(conta: EmSegundoPlano) -> DesenhosDaObra {
        let (tx, rx) = channel();
        DesenhosDaObra { conta, tx, rx, origens: HashMap::new(), revisoes: HashMap::new(), abrir: None, revisao: None, levantamento: None }
    }

    fn uid_ativo(cad: &CadApp) -> Option<u64> {
        cad.session.state().ok().map(|st| st.uid)
    }

    /// Uma vez por quadro, com o programa liberado: atende o menu Obras, recebe as respostas do Obras e conta à
    /// interface de onde veio o desenho ativo.
    pub fn sincronizar(&mut self, cad: &mut CadApp) {
        cad.obras.desenhos = true;
        match cad.obras.pedido.take() {
            Some(PedidoObras::Abrir) => self.abrir_dialogo(),
            Some(PedidoObras::SalvarRevisao) => self.salvar_revisao(cad),
            Some(PedidoObras::Levantamento) => self.abrir_levantamento(cad),
            None => {}
        }
        while let Ok(chegada) = self.rx.try_recv() {
            self.receber(cad, chegada);
        }
        cad.obras.origem = Self::uid_ativo(cad).and_then(|uid| self.origens.get(&uid)).map(Origem::titulo);
        // As origens de todas as abas, para os agentes (`documents.list`).
        if cad.obras.origens.len() != self.origens.len() || self.origens.keys().any(|uid| !cad.obras.origens.contains_key(uid)) {
            cad.obras.origens = self.origens.iter().map(|(uid, origem)| (*uid, origem.titulo())).collect();
        }
    }

    fn receber(&mut self, cad: &mut CadApp, chegada: Chegada) {
        match chegada {
            Chegada::Obras(r) => {
                if let Some(a) = &mut self.abrir {
                    a.obras = Some(r);
                }
            }
            Chegada::Documentos(obra_id, r) => {
                if let Some(a) = self.abrir.as_mut().filter(|a| a.obra.as_ref().is_some_and(|o| o.id == obra_id)) {
                    a.documentos = Some(r);
                }
            }
            Chegada::Baixado(origem, r) => self.abrir_baixado(cad, origem, r),
            Chegada::Revisao(uid, r) => {
                if let Ok(enviado) = &r {
                    if let Some(id) = enviado.documento_id {
                        self.revisoes.insert(uid, id);
                    }
                    if let Some(st) = cad.session.docs.iter_mut().find(|d| d.uid == uid) {
                        // Salvo no Obras: fechar a aba não pergunta de novo.
                        st.saved = st.drawing().clone();
                    }
                }
                self.revisao = Some(match r {
                    Ok(enviado) => Revisao::Salva(enviado),
                    Err(e) => Revisao::Erro(e),
                });
            }
            Chegada::Servicos(r) => {
                if let (Some(l), Ok(servicos)) = (&mut self.levantamento, r) {
                    l.servicos = servicos;
                }
            }
            Chegada::Levantamento(r) => {
                if let Some(l) = &mut self.levantamento {
                    l.enviando = false;
                    l.resultado = Some(r.map(|v| (resumo_do_levantamento(&v), texto(&v, "link"))));
                }
            }
        }
    }

    // ── Abrir ─────────────────────────────────────────────────────────────────────────────────────────────────────────

    fn abrir_dialogo(&mut self) {
        self.abrir = Some(Abrir::default());
        self.buscar_obras(String::new());
    }

    fn buscar_obras(&mut self, busca: String) {
        let tx = self.tx.clone();
        let mut args = json!({ "limite": 100 });
        if !busca.trim().is_empty() {
            args["busca"] = json!(busca.trim());
        }
        self.conta.ferramenta(
            "obras_listar",
            args,
            Box::new(move |r| drop(tx.send(Chegada::Obras(r.map(|v| obras_da_resposta(&v)).map_err(|e| e.to_string()))))),
        );
    }

    fn escolher_obra(&mut self, obra: Obra) {
        let Some(a) = &mut self.abrir else { return };
        if a.obra.as_ref() == Some(&obra) {
            return;
        }
        a.obra = Some(obra.clone());
        a.documentos = None;
        a.documento = None;
        a.erro = None;
        let tx = self.tx.clone();
        let id = obra.id;
        self.conta.ferramenta(
            "documentos_listar",
            json!({ "obraId": id }),
            Box::new(move |r| drop(tx.send(Chegada::Documentos(id, r.map(|v| desenhos_da_resposta(&v)).map_err(|e| e.to_string()))))),
        );
    }

    fn baixar(&mut self) {
        let Some(a) = &mut self.abrir else { return };
        let (Some(obra), Some(Ok(documentos)), Some(id)) = (&a.obra, &a.documentos, a.documento) else { return };
        let Some(doc) = documentos.iter().find(|d| d.id == id) else { return };
        let origem =
            Origem { obra_id: obra.id, numero: obra.numero.clone(), descricao: obra.descricao.clone(), documento_id: doc.id, nome: doc.nome.clone() };
        a.baixando = true;
        a.erro = None;
        let tx = self.tx.clone();
        self.conta.executar(Box::new(move |conta| {
            let r = conta.baixar_anexo(origem.obra_id, origem.documento_id).map(|anexo| anexo.bytes).map_err(|e| e.to_string());
            let _ = tx.send(Chegada::Baixado(origem, r));
        }));
    }

    /// O desenho baixado vira aba nova, com a origem guardada e a obra no título.
    fn abrir_baixado(&mut self, cad: &mut CadApp, origem: Origem, r: Result<Vec<u8>, String>) {
        let bytes = match r {
            Ok(b) => b,
            Err(e) => {
                if let Some(a) = &mut self.abrir {
                    a.baixando = false;
                    a.erro = Some(e);
                }
                return;
            }
        };
        let antes: HashSet<u64> = cad.session.docs.iter().map(|d| d.uid).collect();
        cad.open_bytes(&origem.nome, &bytes);
        let nova = cad.session.state_mut().ok().filter(|st| !antes.contains(&st.uid)).map(|st| {
            st.title = origem.titulo();
            st.uid
        });
        match nova {
            Some(uid) => {
                cad.set_status(format!("Aberto do Obras: {}", origem.titulo()));
                self.origens.insert(uid, origem);
                self.abrir = None;
            }
            None => {
                if let Some(a) = &mut self.abrir {
                    a.baixando = false;
                    a.erro = Some(format!("O Obras CAD não abriu {}: veja a linha de comando.", origem.nome));
                }
            }
        }
    }

    // ── Revisão ──────────────────────────────────────────────────────────────────────────────────────────────────────

    fn salvar_revisao(&mut self, cad: &mut CadApp) {
        let Some(uid) = Self::uid_ativo(cad) else { return };
        let Some(origem) = self.origens.get(&uid).cloned() else { return };
        let bytes = cad.session.execute("document.bytes", &json!({ "format": origem.formato() })).map_err(|e| e.to_string()).and_then(|v| {
            v.get("data")
                .and_then(Value::as_str)
                .and_then(cadcraft_engine::cmd::file::base64_decode)
                .ok_or_else(|| "o desenho não pôde ser gravado".to_string())
        });
        let bytes = match bytes {
            Ok(b) => b,
            Err(e) => {
                self.revisao = Some(Revisao::Erro(format!("Não foi possível gravar {}: {e}", origem.nome)));
                return;
            }
        };
        self.revisao = Some(Revisao::Salvando(origem.nome.clone()));
        let tx = self.tx.clone();
        self.conta.executar(Box::new(move |conta| {
            // `revisao_de` é sempre o original: a segunda revisão também aponta para ele.
            let r = conta.enviar_arquivo(origem.obra_id, &origem.nome, &bytes, Some(origem.documento_id), None, None).map_err(|e| e.to_string());
            let _ = tx.send(Chegada::Revisao(uid, r));
        }));
    }

    // ── Levantamento ─────────────────────────────────────────────────────────────────────────────────────────────────

    fn abrir_levantamento(&mut self, cad: &mut CadApp) {
        let Some(uid) = Self::uid_ativo(cad) else { return };
        let Some(origem) = self.origens.get(&uid).cloned() else { return };
        let insunits = cad.session.doc().ok().and_then(|d| d.header.get("INSUNITS")).and_then(|v| v.as_i64());
        let alterado = cad.session.state().is_ok_and(|st| st.is_dirty());
        let documento_id = self.revisoes.get(&uid).copied().unwrap_or(origem.documento_id);
        let (medidas, resultado) = match levantamento::medir(&mut cad.session) {
            Ok(m) => (m, None),
            Err(e) => (Vec::new(), Some(Err(format!("Não foi possível medir o desenho: {e}")))),
        };
        let ligacoes =
            medidas.iter().map(|m| Ligacao { servico: String::new(), unidade: UnidadeDoServico::sugerida(m), area: String::new() }).collect();
        let tx = self.tx.clone();
        self.conta.ferramenta(
            "levantamento_cad_servicos",
            json!({ "obraId": origem.obra_id }),
            Box::new(move |r| drop(tx.send(Chegada::Servicos(r.map(|v| servicos_da_resposta(&v)).map_err(|e| e.to_string()))))),
        );
        self.levantamento = Some(Levantamento {
            origem,
            documento_id,
            alterado,
            medidas,
            ligacoes,
            unidade: UnidadeDoDesenho::do_insunits(insunits),
            servicos: Vec::new(),
            enviando: false,
            resultado,
        });
    }

    fn enviar_levantamento(&mut self) {
        let Some(l) = &mut self.levantamento else { return };
        let ligacoes = ligacoes_para_o_obras(&l.medidas, &l.ligacoes);
        if ligacoes.is_empty() {
            l.resultado = Some(Err("Escreva o serviço de ao menos uma camada.".into()));
            return;
        }
        l.enviando = true;
        l.resultado = None;
        let args = json!({
            "obraId": l.origem.obra_id,
            "documentoId": l.documento_id,
            "desenho": l.unidade.codigo(),
            "medidas": l.medidas.iter().map(MedidaDaCamada::json).collect::<Vec<_>>(),
            "ligacoes": ligacoes,
        });
        let tx = self.tx.clone();
        self.conta.ferramenta("levantamento_cad_enviar", args, Box::new(move |r| drop(tx.send(Chegada::Levantamento(r.map_err(|e| e.to_string()))))));
    }

    // ── Janelas ──────────────────────────────────────────────────────────────────────────────────────────────────────

    /// As janelas do menu Obras, depois da interface do CAD.
    pub fn mostrar(&mut self, ctx: &egui::Context) {
        self.janela_abrir(ctx);
        self.janela_revisao(ctx);
        self.janela_levantamento(ctx);
    }

    fn janela_abrir(&mut self, ctx: &egui::Context) {
        let Some(a) = &mut self.abrir else { return };
        let t = cadcraft_ui_egui::theme::Tokens::get();
        let mut aberta = true;
        let (mut buscar, mut escolhida, mut abrir, mut cancelar) = (None, None, false, false);
        egui::Window::new("Abrir desenho do Obras")
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.content_rect().center())
            .id(egui::Id::unique("obras-abrir"))
            .open(&mut aberta)
            .collapsible(false)
            .default_size(vec2(620.0, 520.0))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let campo = ui.add(egui::TextEdit::singleline(&mut a.busca).hint_text("Número ou descrição da obra").desired_width(420.0));
                    let enter = campo.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if ui.button("Buscar").clicked() || enter {
                        buscar = Some(a.busca.clone());
                    }
                });
                ui.add_space(6.0);
                ui.label(RichText::new("Obras").strong());
                egui::ScrollArea::vertical().id_salt("obras-abrir-obras").max_height(190.0).auto_shrink([false, true]).show(ui, |ui| {
                    match &a.obras {
                        None => {
                            ui.label(RichText::new("Carregando as obras…").color(t.text_dim));
                        }
                        Some(Err(e)) => {
                            ui.label(RichText::new(e).color(t.warn));
                        }
                        Some(Ok(obras)) if obras.is_empty() => {
                            ui.label(RichText::new("Nenhuma obra encontrada.").color(t.text_dim));
                        }
                        Some(Ok(obras)) => {
                            for obra in obras {
                                let marcada = a.obra.as_ref().is_some_and(|o| o.id == obra.id);
                                if ui.selectable_label(marcada, obra.rotulo()).clicked() {
                                    escolhida = Some(obra.clone());
                                }
                            }
                        }
                    }
                });
                ui.separator();
                ui.label(RichText::new("Desenhos (DXF e DWG) da obra").strong());
                egui::ScrollArea::vertical().id_salt("obras-abrir-desenhos").max_height(170.0).auto_shrink([false, true]).show(ui, |ui| {
                    match (&a.obra, &a.documentos) {
                        (None, _) => {
                            ui.label(RichText::new("Escolha uma obra acima.").color(t.text_dim));
                        }
                        (Some(_), None) => {
                            ui.label(RichText::new("Carregando os documentos…").color(t.text_dim));
                        }
                        (Some(_), Some(Err(e))) => {
                            ui.label(RichText::new(e).color(t.warn));
                        }
                        (Some(_), Some(Ok(docs))) if docs.is_empty() => {
                            ui.label(RichText::new("Esta obra não tem desenho DXF nem DWG anexado.").color(t.text_dim));
                        }
                        (Some(_), Some(Ok(docs))) => {
                            for d in docs {
                                let r = ui.selectable_label(a.documento == Some(d.id), d.rotulo());
                                if r.clicked() {
                                    a.documento = Some(d.id);
                                }
                                if r.double_clicked() {
                                    a.documento = Some(d.id);
                                    abrir = true;
                                }
                            }
                        }
                    }
                });
                ui.add_space(6.0);
                if let Some(e) = &a.erro {
                    ui.label(RichText::new(e).color(t.warn));
                }
                ui.horizontal(|ui| {
                    let pode = a.documento.is_some() && !a.baixando;
                    if ui.add_enabled(pode, egui::Button::new(if a.baixando { "Baixando…" } else { "Abrir desenho" })).clicked() {
                        abrir = true;
                    }
                    if ui.button("Cancelar").clicked() {
                        cancelar = true;
                    }
                });
            });
        if !aberta || cancelar {
            self.abrir = None;
            return;
        }
        if let Some(b) = buscar {
            a.obras = None;
            self.buscar_obras(b);
        }
        if let Some(obra) = escolhida {
            self.escolher_obra(obra);
        }
        if abrir {
            self.baixar();
        }
    }

    fn janela_revisao(&mut self, ctx: &egui::Context) {
        let Some(r) = &self.revisao else { return };
        let t = cadcraft_ui_egui::theme::Tokens::get();
        let mut aberta = true;
        let mut fechar = false;
        egui::Window::new("Revisão no Obras")
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.content_rect().center())
            .id(egui::Id::unique("obras-revisao"))
            .open(&mut aberta)
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                ui.set_min_width(380.0);
                match r {
                    Revisao::Salvando(nome) => {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(format!("Salvando a revisão de {nome} no Obras…"));
                        });
                    }
                    Revisao::Salva(enviado) => {
                        ui.label(RichText::new("Revisão salva no Obras.").strong());
                        ui.label(format!("Documento novo: {}", enviado.nome));
                        ui.label(RichText::new("O original não mudou; a revisão aponta para ele.").color(t.text_dim));
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            if !enviado.link.is_empty() && ui.link("Abrir no Obras").clicked() {
                                let _ = obras_conta::abrir_no_navegador(&enviado.link);
                            }
                            if ui.button("Fechar").clicked() {
                                fechar = true;
                            }
                        });
                    }
                    Revisao::Erro(e) => {
                        ui.label(RichText::new("A revisão não foi salva.").strong());
                        ui.label(RichText::new(e).color(t.warn));
                        if ui.button("Fechar").clicked() {
                            fechar = true;
                        }
                    }
                }
            });
        if !aberta || fechar {
            self.revisao = None;
        }
    }

    fn janela_levantamento(&mut self, ctx: &egui::Context) {
        let Some(l) = &mut self.levantamento else { return };
        let t = cadcraft_ui_egui::theme::Tokens::get();
        let mut aberta = true;
        let mut enviar = false;
        egui::Window::new("Levar camadas para o levantamento")
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.content_rect().center())
            .id(egui::Id::unique("obras-levantamento"))
            .open(&mut aberta)
            .collapsible(false)
            .default_size(vec2(900.0, 460.0))
            .show(ctx, |ui| {
                ui.label(format!("{} — {}", l.origem.titulo(), l.origem.descricao));
                if l.alterado {
                    ui.label(
                        RichText::new(
                            "O desenho tem alterações que não foram salvas no Obras: salve a revisão antes, para o levantamento apontar para ela.",
                        )
                        .color(t.warn),
                    );
                }
                ui.horizontal(|ui| {
                    ui.label("Unidade do desenho:");
                    for u in UnidadeDoDesenho::TODAS {
                        ui.selectable_value(&mut l.unidade, u, u.codigo());
                    }
                    ui.label(RichText::new("(sugerida pelo INSUNITS do arquivo)").color(t.text_dim));
                });
                ui.add_space(4.0);
                if l.medidas.is_empty() && l.resultado.is_none() {
                    ui.label(RichText::new("O desenho não tem camada com objetos para medir.").color(t.text_dim));
                }
                egui::ScrollArea::vertical().id_salt("obras-levantamento-tabela").max_height(300.0).auto_shrink([false, true]).show(ui, |ui| {
                    egui::Grid::new("obras-levantamento-grade").striped(true).num_columns(8).spacing(vec2(10.0, 4.0)).show(ui, |ui| {
                        for titulo in ["Camada", "Objetos", "Área (m²)", "Comprimento (m)", "Serviço", "", "Unidade", "Área do orçamento"] {
                            ui.label(RichText::new(titulo).strong());
                        }
                        ui.end_row();
                        for (i, (m, lig)) in l.medidas.iter().zip(l.ligacoes.iter_mut()).enumerate() {
                            ui.label(&m.camada);
                            ui.label(m.objetos.to_string());
                            ui.label(format!("{:.2}", levantamento::quantidade_da_camada(m, UnidadeDoServico::M2, l.unidade)));
                            ui.label(format!("{:.2}", levantamento::quantidade_da_camada(m, UnidadeDoServico::M, l.unidade)));
                            ui.add_sized(vec2(240.0, 22.0), egui::TextEdit::singleline(&mut lig.servico).hint_text("Serviço"));
                            ui.add_enabled_ui(!l.servicos.is_empty(), |ui| {
                                ui.menu_button("▾", |ui| {
                                    for s in &l.servicos {
                                        if ui.button(format!("{} ({})", s.servico, s.unidade)).clicked() {
                                            lig.servico = s.servico.clone();
                                            if let Some(u) = UnidadeDoServico::do_codigo(&s.unidade) {
                                                lig.unidade = u;
                                            }
                                            if lig.area.trim().is_empty() {
                                                lig.area = s.area.clone();
                                            }
                                            ui.close();
                                        }
                                    }
                                })
                                .response
                                .on_hover_text("Serviços que o levantamento da obra já tem");
                            });
                            egui::ComboBox::from_id_salt(("obras-unidade", i)).width(64.0).selected_text(lig.unidade.codigo()).show_ui(ui, |ui| {
                                for u in UnidadeDoServico::TODAS {
                                    ui.selectable_value(&mut lig.unidade, u, u.codigo());
                                }
                            });
                            ui.add_sized(vec2(150.0, 22.0), egui::TextEdit::singleline(&mut lig.area).hint_text("Ex.: Pavimentação"));
                            ui.end_row();
                        }
                    });
                });
                ui.add_space(6.0);
                match &l.resultado {
                    Some(Ok((resumo, link))) => {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(format!("Enviado ao levantamento: {resumo}")).strong());
                            if !link.is_empty() && ui.link("Abrir no Obras").clicked() {
                                let _ = obras_conta::abrir_no_navegador(link);
                            }
                        });
                    }
                    Some(Err(e)) => {
                        ui.label(RichText::new(e).color(t.warn));
                    }
                    None => {}
                }
                ui.horizontal(|ui| {
                    let texto = if l.enviando { "Enviando…" } else { "Enviar ao levantamento" };
                    if ui.add_enabled(!l.enviando && !l.medidas.is_empty(), egui::Button::new(texto)).clicked() {
                        enviar = true;
                    }
                    ui.label(
                        RichText::new("m² soma as áreas das formas fechadas; m, as linhas abertas e os perímetros; un conta os objetos.")
                            .color(t.text_dim),
                    );
                });
            });
        if !aberta {
            self.levantamento = None;
        } else if enviar {
            self.enviar_levantamento();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Da resposta do Obras saem só os desenhos anexados (DXF e DWG com documentoId), e o resumo do levantamento diz a
    /// revisão e quantas linhas.
    #[test]
    fn le_as_respostas_do_obras() {
        let docs = json!({ "documentos": [
            { "documentoId": 154, "nome": "Planta.DXF", "tamanhoBytes": 2048, "criadoEm": "2026-11-29T10:00:00Z" },
            { "documentoId": 155, "nome": "memorial.pdf" },
            { "documentoId": null, "nome": "gerado.dwg" },
            { "documentoId": 156, "nome": "base.dwg" },
        ] });
        let ids: Vec<i64> = desenhos_da_resposta(&docs).iter().map(|d| d.id).collect();
        assert_eq!(ids, [154, 156]);
        let r = json!({ "ok": true, "revisao": 3, "rotulo": "Rev.3 — CAD", "linhas": 1, "aviso": null });
        assert_eq!(resumo_do_levantamento(&r), "Rev.3 — CAD, 1 linha");
        let origem = Origem { obra_id: 1, numero: "12/2026".into(), descricao: String::new(), documento_id: 154, nome: "Base.DWG".into() };
        assert_eq!(origem.formato(), "dwg");
        assert!(origem.titulo().contains("Obra 12/2026"));
    }

    /// Só as camadas com serviço vão ao Obras, com a unidade escolhida.
    #[test]
    fn so_as_camadas_com_servico_sao_enviadas() {
        let m = |c: &str| MedidaDaCamada { camada: c.into(), ..Default::default() };
        let l = |s: &str, u| Ligacao { servico: s.into(), unidade: u, area: " Pavimentação ".into() };
        let enviadas = ligacoes_para_o_obras(&[m("A"), m("B")], &[l("  ", UnidadeDoServico::M), l(" CBUQ ", UnidadeDoServico::M2)]);
        assert_eq!(enviadas, [json!({ "camada": "B", "servico": "CBUQ", "unidade": "m²", "area": "Pavimentação" })]);
    }
}

/// De ponta a ponta contra um Obras de verdade (não roda no CI): entrar com a conta, abrir um DXF da obra pelo diálogo,
/// desenhar uma polilinha fechada numa camada nova, salvar duas revisões e levar a camada ao levantamento. Precisa do
/// Obras (`OBRAS_SERVIDOR`), do programa no papel do navegador (`OBRAS_NAVEGADOR`, o script da ZZ TESTE) e da obra e do
/// documento de teste (`OBRAS_TESTE_OBRA`, `OBRAS_TESTE_DOCUMENTO`; padrão 289 e 154). Com `OBRAS_CAPTURAS=<pasta>`, grava
/// uma imagem de cada passo. Grava SÓ na obra de teste.
///
/// `OBRAS_SERVIDOR=… OBRAS_NAVEGADOR=… cargo test -p cadcraft desenhos_obra::ponta_a_ponta -- --ignored --nocapture`
#[cfg(test)]
mod ponta_a_ponta {
    use std::path::{Path, PathBuf};
    use std::time::{Duration, Instant};

    use cadcraft_engine::Session;
    use cadcraft_ui_egui::{CadApp, Services};
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;
    use serde_json::json;

    use super::{DesenhosDaObra, Revisao, UnidadeDoServico};
    use crate::conta_obras::ContaObras;

    /// O app desktop em miniatura, na ordem do `main.rs`.
    struct Janela {
        cad: CadApp,
        conta: ContaObras,
        desenhos: DesenhosDaObra,
    }

    impl Janela {
        fn quadro(&mut self, ui: &mut egui::Ui) {
            let ctx = ui.ctx().clone();
            self.conta.sincronizar(&mut self.cad);
            if self.conta.liberado() {
                self.desenhos.sincronizar(&mut self.cad);
            }
            self.cad.logic(&ctx);
            if self.conta.liberado() {
                self.cad.ui(ui);
                self.desenhos.mostrar(&ctx);
            } else {
                self.conta.tela_de_bloqueio(ui, false);
            }
        }
    }

    fn esperar(h: &mut Harness<'_, Janela>, limite: Duration, pronto: impl Fn(&Janela) -> bool) -> bool {
        let inicio = Instant::now();
        while inicio.elapsed() < limite {
            h.run_steps(2);
            if pronto(h.state()) {
                h.run_steps(4);
                return true;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        false
    }

    fn capturar(h: &mut Harness<'_, Janela>, pasta: Option<&Path>, nome: &str) {
        if let Some(pasta) = pasta {
            h.render().unwrap().save(pasta.join(nome)).unwrap();
        }
    }

    /// Abre um item do menu Obras como a pessoa: o menu na barra e o item.
    fn menu_obras(h: &mut Harness<'_, Janela>, item: &str) {
        let obras = h.query_all_by_label("Obras").min_by(|a, b| a.rect().min.y.total_cmp(&b.rect().min.y));
        obras.expect("o menu Obras").click();
        h.run_steps(3);
        h.get_by_label(item).click();
        h.run_steps(3);
    }

    fn numero_do_ambiente(nome: &str, padrao: i64) -> i64 {
        std::env::var(nome).ok().and_then(|v| v.trim().parse().ok()).unwrap_or(padrao)
    }

    #[test]
    #[ignore = "precisa do Obras (OBRAS_SERVIDOR), do navegador de teste (OBRAS_NAVEGADOR) e da obra de teste"]
    fn abrir_salvar_revisao_e_levar_ao_levantamento() {
        let capturas = std::env::var_os("OBRAS_CAPTURAS").map(PathBuf::from);
        let capturas = capturas.as_deref();
        let (obra_id, documento_id) = (numero_do_ambiente("OBRAS_TESTE_OBRA", 289), numero_do_ambiente("OBRAS_TESTE_DOCUMENTO", 154));
        // Os formatos de arquivo (DXF, DWG), como o `main` liga.
        crate::install_io();
        let pasta = std::env::temp_dir().join(format!("obras-cad-desenhos-teste-{}", std::process::id()));
        let mut cad = CadApp::new(Session::new(), Services::default());
        cad.system_languages = vec!["pt-BR".into()];
        cad.ui.in_window_menu = true;
        cad.ui.start_tab = false;
        cad.obras.desenhos = true;
        let conta = ContaObras::iniciar(&egui::Context::default(), pasta.clone());
        let desenhos = DesenhosDaObra::new(conta.conta());
        let mut h = Harness::builder()
            .with_context_setup(cadcraft_ui_egui::framework::install_headless)
            .with_size(egui::vec2(1440.0, 900.0))
            .with_pixels_per_point(2.0)
            .wgpu()
            .build_ui_state(|ui, janela: &mut Janela| janela.quadro(ui), Janela { cad, conta, desenhos });
        h.set_render_cursor(false);

        // 0. Entrar com a conta do Obras (a ZZ TESTE, pelo navegador de teste).
        assert!(esperar(&mut h, Duration::from_secs(60), |j| !j.conta.conta().painel().ocupado));
        if !h.state().conta.liberado() {
            h.get_by_label("Entrar com a conta do Obras").click();
            assert!(esperar(&mut h, Duration::from_secs(180), |j| j.conta.liberado() && !j.conta.conta().painel().ocupado), "o login não liberou");
        }
        eprintln!("conta: {:?}", h.state().cad.obras.rotulo);

        // 1. Obras ▸ Abrir desenho do Obras…: a obra de teste e o DXF de teste.
        menu_obras(&mut h, "Abrir desenho do Obras…");
        assert!(esperar(&mut h, Duration::from_secs(60), |j| j.desenhos.abrir.as_ref().is_some_and(|a| a.obras.is_some())));
        let obra = {
            let a = h.state().desenhos.abrir.as_ref().expect("o diálogo de abrir");
            match &a.obras {
                Some(Ok(obras)) => {
                    obras.iter().find(|o| o.id == obra_id).cloned().unwrap_or_else(|| panic!("a obra {obra_id} não está na lista: {obras:?}"))
                }
                other => panic!("as obras não vieram: {other:?}"),
            }
        };
        h.get_by_label(&obra.rotulo()).click();
        assert!(esperar(&mut h, Duration::from_secs(60), |j| j.desenhos.abrir.as_ref().is_some_and(|a| a.documentos.is_some())));
        let documento = {
            let a = h.state().desenhos.abrir.as_ref().expect("o diálogo de abrir");
            match &a.documentos {
                Some(Ok(docs)) => {
                    docs.iter().find(|d| d.id == documento_id).cloned().unwrap_or_else(|| panic!("o documento {documento_id} não está: {docs:?}"))
                }
                other => panic!("os documentos não vieram: {other:?}"),
            }
        };
        h.get_by_label(&documento.rotulo()).click();
        h.run_steps(3);
        capturar(&mut h, capturas, "c3-01-abrir-desenho-do-obras.png");
        h.get_by_label("Abrir desenho").click();
        let abriu = esperar(&mut h, Duration::from_secs(120), |j| j.desenhos.abrir.is_none() && j.cad.obras.origem.is_some());
        let estado = h.state().desenhos.abrir.as_ref().map(|a| (a.baixando, a.erro.clone(), a.documento));
        assert!(abriu, "o desenho não abriu: {estado:?}; linha de comando: {:?}", h.state().cad.session.log.iter().rev().take(5).collect::<Vec<_>>());
        let titulo = h.state().cad.session.state().map(|st| st.title.clone()).unwrap_or_default();
        assert!(titulo.contains(&format!("Obra {}", obra.numero)), "{titulo}");
        let _ = h.state_mut().cad.run("zoom", json!({ "extents": true }));
        h.run_steps(4);
        capturar(&mut h, capturas, "c3-02-aba-com-a-obra.png");

        // 2. Uma polilinha fechada numa camada nova, e a revisão (duas vezes: as duas apontam para o original).
        {
            let cad = &mut h.state_mut().cad;
            cad.run("layer.new", json!({ "name": "CBUQ-E2E", "color": 2, "current": true })).unwrap();
            let caixa = cad
                .session
                .state()
                .ok()
                .map(|st| st.doc.extents(&st.space))
                .filter(|b| b.width().is_finite() && b.width() > 0.0 && b.height() > 0.0)
                .map(|b| (b.min.x, b.min.y, b.width(), b.height()));
            let (x, y, l, a) = caixa.unwrap_or((0.0, 0.0, 100.0, 40.0));
            let v = |fx: f64, fy: f64| json!([x + fx * l, y + fy * a]);
            cad.run("pline", json!({ "vertices": [v(0.2, 0.2), v(0.6, 0.2), v(0.6, 0.45), v(0.2, 0.45)], "closed": true })).unwrap();
        }
        h.run_steps(4);
        for vez in 1..=2 {
            menu_obras(&mut h, "Salvar revisão no Obras");
            assert!(esperar(&mut h, Duration::from_secs(120), |j| !matches!(j.desenhos.revisao, Some(Revisao::Salvando(_)) | None)));
            match &h.state().desenhos.revisao {
                Some(Revisao::Salva(e)) => eprintln!("revisão {vez}: documento {:?}, {}", e.documento_id, e.nome),
                Some(Revisao::Erro(e)) => panic!("a revisão {vez} falhou: {e}"),
                _ => panic!("a revisão {vez} não terminou"),
            }
            if vez == 1 {
                capturar(&mut h, capturas, "c3-03-revisao-salva.png");
            }
            // "Fechar" também é o botão das abas: a janela da revisão fecha pelo estado.
            h.state_mut().desenhos.revisao = None;
            h.run_steps(3);
        }
        assert_eq!(h.state().desenhos.origens.values().map(|o| o.documento_id).collect::<Vec<_>>(), [documento_id], "a origem não muda");

        // 3. Levar a camada nova ao levantamento, em m².
        menu_obras(&mut h, "Levar camadas para o levantamento…");
        assert!(esperar(&mut h, Duration::from_secs(30), |j| j.desenhos.levantamento.is_some()));
        {
            let l = h.state_mut().desenhos.levantamento.as_mut().expect("o diálogo do levantamento");
            let i = l.medidas.iter().position(|m| m.camada == "CBUQ-E2E").expect("a camada nova medida");
            assert!(l.medidas[i].formas >= 1 && l.medidas[i].area > 0.0, "{:?}", l.medidas[i]);
            l.ligacoes[i].servico = "Pavimento em CBUQ (teste e2e)".into();
            l.ligacoes[i].unidade = UnidadeDoServico::M2;
            l.ligacoes[i].area = "Pavimentação".into();
            eprintln!("medida: {:?}, desenho em {}", l.medidas[i], l.unidade.codigo());
        }
        h.run_steps(4);
        capturar(&mut h, capturas, "c3-04-tabela-de-camadas.png");
        h.get_by_label("Enviar ao levantamento").click();
        assert!(esperar(&mut h, Duration::from_secs(120), |j| j.desenhos.levantamento.as_ref().is_some_and(|l| l.resultado.is_some())));
        match h.state().desenhos.levantamento.as_ref().and_then(|l| l.resultado.clone()) {
            Some(Ok((resumo, link))) => eprintln!("levantamento: {resumo} ({link})"),
            other => panic!("o levantamento falhou: {other:?}"),
        }
        capturar(&mut h, capturas, "c3-05-levantamento-enviado.png");

        // 4. Sair da conta (o token sai do cofre).
        h.state_mut().cad.run("ui.obras.sair", json!({})).unwrap();
        assert!(esperar(&mut h, Duration::from_secs(30), |j| !j.conta.liberado()));
        let _ = std::fs::remove_dir_all(&pasta);
    }
}
