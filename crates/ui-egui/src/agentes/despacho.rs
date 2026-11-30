//! Cada pedido de agente no desenho e na linha de comando da sua sessão, com o usuário na aba dele.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};

use super::{Acao, Agentes, resumo};
use crate::CadApp;
use crate::control::{self, ControlRequest, Outcome};

/// Quanto um pedido de um agente pausado espera antes de voltar "pausado pelo usuário" (o canal de
/// controle espera 60 s pela resposta).
pub const ESPERA_PAUSADO_MS: f64 = 20_000.0;
pub const PAUSADO: &str = "pausado pelo usuário no Obras CAD: o pedido não rodou; tente de novo mais tarde";
pub const DESLIGADO: &str = "desligado pelo usuário no Obras CAD: este agente não pode mais mandar pedidos nesta sessão do app";
const FECHADO: &str =
    "o desenho desta sessão foi fechado; veja os abertos com list_drawings e escolha um com use_drawing, ou crie um com new_drawing";

/// Os métodos que não mexem em desenho nem em linha de comando: rodam como antes, sem trocar nada.
fn sem_desenho(metodo: &str) -> bool {
    matches!(
        metodo,
        "ping"
            | "documents.list"
            | "documents.use"
            | "control.methods"
            | "engine.commands"
            | "ui.inspect"
            | "ui.elements"
            | "ui.focus"
            | "ui.menu.list"
            | "ui.move"
            | "ui.click"
            | "ui.drag"
            | "ui.key"
            | "ui.text"
            | "ui.set"
            | "ui.resize"
            | "ui.screenshot"
            | "app.quit"
    )
}

/// Um comando da interface (`ui.*`: painéis, encaixe, o painel Agentes) mandado pelo canal: mexe na
/// janela, não num desenho, e não faz de quem mandou um agente na lista.
fn da_interface(req: &ControlRequest) -> bool {
    matches!(req.method.as_str(), "engine.execute" | "command")
        && req.params.get("command").or_else(|| req.params.get("id")).and_then(Value::as_str).is_some_and(|c| c.starts_with("ui."))
}

/// O pedido de um agente pausado fica esperando (`None`); os outros seguem.
pub fn reter(app: &mut CadApp, req: ControlRequest) -> Option<ControlRequest> {
    let Some(id) = &req.sessao else { return Some(req) };
    if app.obras.bloqueado || da_interface(&req) {
        return Some(req);
    }
    let Some(i) = app.agentes.indice(&id.id) else { return Some(req) };
    let s = app.agentes.sessoes.get_mut(i)?;
    if s.pausado && !s.desligado {
        s.retidos.push_back((req, crate::now_ms()));
        return None;
    }
    Some(req)
}

/// Os pedidos que podem rodar agora, na ordem: os das sessões soltas. Os que esperaram demais
/// numa sessão pausada voltam "pausado pelo usuário" sem rodar.
pub fn liberados(app: &mut CadApp, ctx: &egui::Context) -> Vec<ControlRequest> {
    let agora = crate::now_ms();
    let espera = app.agentes.espera_pausado_ms;
    let mut prontos = Vec::new();
    let mut esperando = false;
    for s in &mut app.agentes.sessoes {
        if !s.pausado || s.desligado {
            prontos.extend(s.retidos.drain(..).map(|(r, _)| r));
            continue;
        }
        while s.retidos.front().is_some_and(|(_, desde)| agora - desde >= espera) {
            let Some((r, _)) = s.retidos.pop_front() else { break };
            if r.begin() {
                let _ = r.reply.send(json!({"ok": false, "error": PAUSADO, "state": "not-run"}));
            }
            let rotulo = resumo::rotulo(&r);
            s.registrar(acao(rotulo, "não rodou: pausado pelo usuário".into(), true, s.ultimo_desenho, Vec::new()));
        }
        esperando |= !s.retidos.is_empty();
    }
    if esperando {
        ctx.request_repaint_after(Duration::from_millis(500));
    }
    prontos
}

fn acao(rotulo: String, resumo: String, erro: bool, desenho: Option<u64>, objetos: Vec<cadcraft_doc::Handle>) -> Acao {
    Acao { numero: 0, em: crate::now_ms(), hora: super::hora_agora(), rotulo, resumo, erro, desenho, objetos }
}

fn erro(msg: &str) -> Outcome {
    Outcome::Done(json!({"ok": false, "error": msg}))
}

/// Roda um pedido do canal de controle: o de um agente, no desenho e na linha de comando da sessão
/// dele, com a aba do usuário de volta no fim; os outros, como sempre.
pub fn executar(app: &mut CadApp, ctx: &egui::Context, req: &ControlRequest) -> Outcome {
    // Bloqueado (sem a conta do Obras), tudo segue recusado como antes.
    if app.obras.bloqueado {
        return control::handle(app, ctx, req);
    }
    let Some(id) = &req.sessao else { return control::handle(app, ctx, req) };
    if app.agentes.indice(&id.id).and_then(|i| app.agentes.sessoes.get(i)).is_some_and(|s| s.desligado) {
        return erro(DESLIGADO);
    }
    if sem_desenho(&req.method) || da_interface(req) {
        return control::handle(app, ctx, req);
    }
    let i = app.agentes.garantir(id);
    na_sessao(app, ctx, req, i)
}

/// O `uid` do desenho da frente.
fn da_frente(app: &CadApp) -> Option<u64> {
    app.session.state().ok().map(|st| st.uid)
}

fn aberto(app: &CadApp, uid: u64) -> bool {
    app.session.indice_do_desenho(uid).is_some()
}

/// O pedido `req` da sessão `i`.
fn na_sessao(app: &mut CadApp, ctx: &egui::Context, req: &ControlRequest, i: usize) -> Outcome {
    let usuario = da_frente(app);
    let inicio = app.ui.start_tab;
    // O desenho do pedido: o da sessão; o do comando que ela deixou esperando; ou a aba da frente.
    let (proprio, em_andamento, ultimo) = match app.agentes.sessoes.get(i) {
        Some(s) => (s.desenho, s.contexto.comando_em_andamento(), s.ultimo_desenho),
        None => return control::handle(app, ctx, req),
    };
    let alvo = match proprio {
        Some(d) if aberto(app, d) => Some(d),
        Some(_) => {
            if let Some(s) = app.agentes.sessoes.get_mut(i) {
                s.desenho = None;
                s.contexto.descartar_comando();
                s.registrar(acao(resumo::rotulo(req), format!("erro: {FECHADO}"), true, None, Vec::new()));
                s.ultima_atividade = Some(crate::now_ms());
            }
            return erro(FECHADO);
        }
        None if em_andamento => match ultimo.filter(|d| aberto(app, *d)) {
            Some(d) => Some(d),
            None => {
                if let Some(s) = app.agentes.sessoes.get_mut(i) {
                    s.contexto.descartar_comando();
                }
                usuario
            }
        },
        None => usuario,
    };

    // Entram a linha de comando e o desenho da sessão.
    let mut contexto = app.agentes.sessoes.get_mut(i).map(|s| std::mem::take(&mut s.contexto)).unwrap_or_default();
    app.session.trocar_contexto(&mut contexto);
    if let Some(uid) = alvo {
        app.session.por_a_frente_por_um_pedido(uid);
    }
    let abertos: HashSet<u64> = app.session.docs.iter().map(|d| d.uid).collect();
    let antes = app.session.state().ok().map(|st| (st.uid, Arc::clone(&st.doc)));
    let linhas = app.session.log.len();

    let saida = control::handle(app, ctx, req);

    let depois = da_frente(app);
    // Voltam a linha de comando do usuário e a aba dele.
    app.session.trocar_contexto(&mut contexto);
    if let Some(s) = app.agentes.sessoes.get_mut(i) {
        s.contexto = contexto;
    }
    if let Some(indice) = usuario.and_then(|u| app.session.indice_do_desenho(u)) {
        app.session.active = indice;
    }
    if inicio || (usuario.is_none() && !app.session.docs.is_empty()) {
        app.ui.start_tab = true;
    }

    // O que mudou.
    let novos: Vec<(u64, String)> = app.session.docs.iter().filter(|d| !abertos.contains(&d.uid)).map(|d| (d.uid, d.title.clone())).collect();
    let fechados = abertos.iter().filter(|u| !aberto(app, **u)).count();
    let dif = antes.as_ref().and_then(|(uid, velho)| app.session.docs.iter().find(|d| d.uid == *uid).map(|st| resumo::diferenca(velho, &st.doc)));

    let Some(s) = app.agentes.sessoes.get_mut(i) else { return saida };
    // O agente fica com o desenho que o pedido deixou na frente quando trocou de desenho (abriu,
    // criou ou escolheu outro).
    let trocou = depois.is_some() && depois != antes.as_ref().map(|(u, _)| *u);
    let novo_proprio = trocou.then_some(depois).flatten();
    if let Some(d) = novo_proprio {
        s.desenho = Some(d);
    }
    if s.desenho.is_some_and(|d| !app.session.docs.iter().any(|x| x.uid == d)) {
        s.desenho = None;
    }
    s.ultimo_desenho = depois;
    s.ultima_atividade = Some(crate::now_ms());

    // A linha de comando mostra o que o agente mandou com o nome dele na frente.
    let marca = format!("[{}]", s.rotulo());
    for l in app.session.log.iter_mut().skip(linhas) {
        if !l.starts_with(&marca) {
            *l = format!("{marca} {l}");
        }
    }

    let mut saida = saida;
    if let Outcome::Done(v) = &mut saida {
        let titulos: Vec<String> = novos.iter().map(|(_, t)| t.clone()).collect();
        let (texto, falhou) = resumo::resumo(req, v, dif.as_ref(), &titulos, fechados);
        let objetos = dif.as_ref().map(resumo::Diferenca::objetos).unwrap_or_default();
        let feito = depois.or(alvo);
        s.registrar(acao(resumo::rotulo(req), texto, falhou, feito, objetos));
        // `open` e `new_drawing` devolvem o desenho, que agora é desta sessão.
        if let Some(d) = novo_proprio
            && v.get("ok").and_then(Value::as_bool) == Some(true)
        {
            let titulo = app.session.docs.iter().find(|x| x.uid == d).map(|x| x.title.clone()).unwrap_or_default();
            let desenho = json!({"id": d, "name": titulo, "yours": true});
            match v.get_mut("result") {
                Some(Value::Object(o)) => {
                    o.insert("drawing".into(), desenho);
                }
                Some(r @ Value::Null) => *r = json!({"drawing": desenho}),
                _ => {}
            }
        }
    }
    seguir(app, i);
    saida
}

/// "Seguir": a aba do usuário vai para o desenho em que o agente seguido trabalha.
fn seguir(app: &mut CadApp, i: usize) {
    let Some(s) = app.agentes.sessoes.get(i) else { return };
    if app.agentes.seguindo.as_deref() != Some(s.id.as_str()) {
        return;
    }
    let Some(d) = s.desenho.or(s.ultimo_desenho) else { return };
    mostrar_desenho(app, d);
}

/// Põe à frente, para o usuário, o desenho `uid` (como clicar na aba dele).
fn mostrar_desenho(app: &mut CadApp, uid: u64) {
    if let Some(indice) = app.session.indice_do_desenho(uid) {
        if indice != app.session.active || app.ui.start_tab {
            let _ = app.run("document.switch", json!({ "index": indice }));
        }
        app.ui.start_tab = false;
    }
}

/// `documents.list` e `documents.use`, com a sessão do pedido (sem ela, só listar e mostrar).
pub fn documentos(app: &mut CadApp, req: &ControlRequest) -> Value {
    // Quem não disse quem é só vira agente na lista quando mexe num desenho.
    let sessao = req.sessao.as_ref().and_then(|id| if id.declarada { Some(app.agentes.garantir(id)) } else { app.agentes.indice(&id.id) });
    match req.method.as_str() {
        "documents.use" => usar(app, sessao, &req.params),
        _ => json!({"ok": true, "result": listar(app, sessao)}),
    }
}

/// `documents.list`: os desenhos abertos, quem usa cada um e qual é o da sessão.
fn listar(app: &CadApp, sessao: Option<usize>) -> Value {
    let agentes: &Agentes = &app.agentes;
    let minha = sessao.and_then(|i| agentes.sessoes.get(i));
    let frente = if app.ui.start_tab { None } else { da_frente(app) };
    let desenhos: Vec<Value> = app
        .session
        .docs
        .iter()
        .map(|d| {
            let usando: Vec<String> =
                agentes.sessoes.iter().filter(|s| s.desenho == Some(d.uid) && !s.desligado).map(super::SessaoAgente::rotulo).collect();
            json!({
                "id": d.uid,
                "name": d.title,
                "path": d.path,
                "obras": app.obras.origens.get(&d.uid),
                "dirty": d.is_dirty(),
                "userTab": frente == Some(d.uid),
                "yours": minha.is_some_and(|s| s.desenho == Some(d.uid)),
                "usedBy": usando,
            })
        })
        .collect();
    json!({
        "drawings": desenhos,
        "session": minha.map(super::SessaoAgente::rotulo),
        "yours": minha.and_then(|s| s.desenho),
        "note": "Sem desenho próprio (yours null), os pedidos desta sessão agem na aba da frente do usuário (userTab).",
    })
}

/// O desenho que `escolha` nomeia: o id, o nome da aba ou o caminho.
fn achar(app: &CadApp, escolha: &Value) -> Option<u64> {
    if let Some(n) = escolha.as_u64() {
        return aberto(app, n).then_some(n);
    }
    let t = escolha.as_str()?.trim();
    if let Ok(n) = t.parse::<u64>()
        && aberto(app, n)
    {
        return Some(n);
    }
    let igual = |a: &str| a.eq_ignore_ascii_case(t);
    app.session
        .docs
        .iter()
        .find(|d| igual(&d.title) || d.path.as_deref().is_some_and(|p| igual(p) || igual(p.rsplit(['/', '\\']).next().unwrap_or(p))))
        .map(|d| d.uid)
}

/// `documents.use {id, show?}`: o desenho passa a ser o da sessão; `show` também o põe à frente do
/// usuário. `id` null solta a sessão (volta a agir na aba da frente).
fn usar(app: &mut CadApp, sessao: Option<usize>, p: &Value) -> Value {
    let mostrar = p.get("show").and_then(Value::as_bool).unwrap_or(false);
    let escolha = p.get("id").or_else(|| p.get("name")).cloned().unwrap_or(Value::Null);
    let alvo = if escolha.is_null() {
        None
    } else {
        match achar(app, &escolha) {
            Some(d) => Some(d),
            None => return json!({"ok": false, "error": format!("nenhum desenho aberto é {escolha}; veja os abertos com list_drawings")}),
        }
    };
    if let Some(i) = sessao {
        // O comando que a sessão deixou esperando pertence ao desenho de antes: termina lá.
        cancelar_na_sessao(app, i);
        if let Some(s) = app.agentes.sessoes.get_mut(i) {
            s.desenho = alvo;
            if alvo.is_some() {
                s.ultimo_desenho = alvo;
            }
            s.ultima_atividade = Some(crate::now_ms());
            let nome = alvo.and_then(|d| app.session.docs.iter().find(|x| x.uid == d)).map(|x| x.title.clone());
            let texto = match &nome {
                Some(n) => format!("passou a usar o desenho {n}{}", if mostrar { " e o mostrou ao usuário" } else { "" }),
                None => "voltou a usar a aba da frente".to_string(),
            };
            s.registrar(acao(format!("use_drawing {}", nome.as_deref().unwrap_or("(nenhum)")), texto, false, alvo, Vec::new()));
        }
    } else if !mostrar {
        return json!({"ok": false, "error": "documents.use sem sessão só serve com show:true"});
    }
    if mostrar && let Some(d) = alvo {
        mostrar_desenho(app, d);
    }
    json!({"ok": true, "result": listar(app, sessao)})
}

/// Cancela o comando que a sessão `i` deixou esperando, no desenho dele.
fn cancelar_na_sessao(app: &mut CadApp, i: usize) {
    let Some(s) = app.agentes.sessoes.get_mut(i) else { return };
    if !s.contexto.comando_em_andamento() {
        return;
    }
    let Some(d) = s.ultimo_desenho.filter(|d| app.session.docs.iter().any(|x| x.uid == *d)) else {
        s.contexto.descartar_comando();
        return;
    };
    let mut contexto = std::mem::take(&mut s.contexto);
    let usuario = da_frente(app);
    app.session.trocar_contexto(&mut contexto);
    app.session.por_a_frente_por_um_pedido(d);
    app.session.cancel();
    app.session.trocar_contexto(&mut contexto);
    if let Some(indice) = usuario.and_then(|u| app.session.indice_do_desenho(u)) {
        app.session.active = indice;
    }
    if let Some(s) = app.agentes.sessoes.get_mut(i) {
        s.contexto = contexto;
    }
}

/// A sessão que os comandos do painel nomeiam (`session`: o id, "Nome #N" ou o número).
fn sessao_do_comando(app: &CadApp, p: &Value) -> Result<String, String> {
    let alvo = p.get("session").ok_or("falta `session`")?;
    let achada = app.agentes.sessoes.iter().find(|s| match alvo {
        Value::String(t) => s.id == *t || s.rotulo().eq_ignore_ascii_case(t) || t.trim_start_matches('#').parse::<u32>().is_ok_and(|n| n == s.numero),
        Value::Number(n) => n.as_u64().is_some_and(|n| n == u64::from(s.numero)),
        _ => false,
    });
    achada.map(|s| s.id.clone()).ok_or_else(|| format!("nenhum agente é {alvo}"))
}

/// Os comandos do painel Agentes (`ui.agentes.*`), que a automação também usa.
pub fn route(app: &mut CadApp, id: &str, p: &Value) -> Option<Result<Value, String>> {
    let p = if p.is_null() { &json!({}) } else { p };
    let r = match id {
        "ui.agentes" | "ui.panel.agentes" => abrir_painel(app),
        "ui.agentes.lista" => Ok(lista(app)),
        "ui.agentes.pausar" => sessao_do_comando(app, p).map(|sid| {
            let pausar = p.get("paused").and_then(Value::as_bool);
            if let Some(s) = app.agentes.sessao_mut(&sid) {
                s.pausado = pausar.unwrap_or(!s.pausado);
                let texto = if s.pausado { "pausado pelo usuário" } else { "solto pelo usuário" };
                s.registrar(acao("Pausar".into(), texto.into(), false, s.ultimo_desenho, Vec::new()));
            }
            lista(app)
        }),
        "ui.agentes.desligar" => sessao_do_comando(app, p).map(|sid| {
            let desligar = p.get("off").and_then(Value::as_bool).unwrap_or(true);
            if let Some(s) = app.agentes.sessao_mut(&sid) {
                s.desligado = desligar;
                if desligar {
                    s.pausado = false;
                    s.contexto.descartar_comando();
                }
                let texto = if desligar { "desligado pelo usuário" } else { "religado pelo usuário" };
                s.registrar(acao("Desligar".into(), texto.into(), false, s.ultimo_desenho, Vec::new()));
            }
            if desligar {
                app.agentes.conexoes.fechar_sessao(&sid);
                if app.agentes.seguindo.as_deref() == Some(sid.as_str()) {
                    app.agentes.seguindo = None;
                }
            }
            lista(app)
        }),
        "ui.agentes.seguir" => {
            let alvo = match p.get("session") {
                None | Some(Value::Null) => Ok(None),
                Some(_) => sessao_do_comando(app, p).map(Some),
            };
            alvo.map(|sid| {
                app.agentes.seguindo = sid.clone();
                if let Some(i) = sid.and_then(|sid| app.agentes.sessoes.iter().position(|s| s.id == sid)) {
                    seguir(app, i);
                }
                lista(app)
            })
        }
        "ui.agentes.mostrar" => sessao_do_comando(app, p).and_then(|sid| mostrar_acao(app, &sid, p.get("action").and_then(Value::as_u64))),
        _ => return None,
    };
    Some(r)
}

/// Abre o painel Agentes. Na primeira vez ele entra como aba ao lado de Propriedades, com a altura
/// dela; depois volta para onde o usuário o deixou.
fn abrir_painel(app: &mut CadApp) -> Result<Value, String> {
    let id = crate::docking::Panel::Agentes.id();
    let tem_lugar = serde_json::to_string(&app.ui.docking).is_ok_and(|w| w.contains(&format!("\"{id}\"")));
    let r = crate::docking::command(app, false, &json!({ "operation": "open", "panel": id }))?;
    if !tem_lugar {
        let _ = crate::docking::command(app, false, &json!({ "operation": "move", "panel": id, "target": "properties", "zone": "tab" }));
    }
    Ok(r)
}

/// Seleciona e enquadra os objetos de uma ação (a mais recente sem `action`), na aba dela.
fn mostrar_acao(app: &mut CadApp, sid: &str, numero: Option<u64>) -> Result<Value, String> {
    let s = app.agentes.sessao(sid).ok_or("agente não encontrado")?;
    let a = match numero {
        Some(n) => s.historico.iter().find(|a| a.numero == n),
        None => s.historico.iter().find(|a| !a.objetos.is_empty()),
    }
    .ok_or("ação não encontrada")?;
    let (desenho, objetos) = (a.desenho, a.objetos.clone());
    let desenho = desenho.ok_or("a ação não foi num desenho")?;
    if app.session.indice_do_desenho(desenho).is_none() {
        return Err("o desenho dessa ação foi fechado".into());
    }
    mostrar_desenho(app, desenho);
    let existem: Vec<String> =
        app.session.doc().map(|d| objetos.iter().filter(|h| d.entity(**h).is_some()).map(|h| h.hex()).collect()).unwrap_or_default();
    if existem.is_empty() {
        return Ok(json!({"selected": 0}));
    }
    app.run("select", json!({ "handles": existem }))?;
    app.run("zoom", json!({ "mode": "object", "handles": existem }))?;
    Ok(json!({"selected": existem.len()}))
}

/// As sessões e o histórico, como o painel mostra (`ui.agentes.lista`).
fn lista(app: &CadApp) -> Value {
    let agora = crate::now_ms();
    let titulo = |uid: Option<u64>| uid.and_then(|u| app.session.docs.iter().find(|d| d.uid == u)).map(|d| d.title.clone());
    let sessoes: Vec<Value> = app
        .agentes
        .sessoes
        .iter()
        .map(|s| {
            json!({
                "id": s.id,
                "name": s.rotulo(),
                "connected": app.agentes.ligada(s),
                "state": app.agentes.situacao(s, agora).texto(),
                "drawing": s.desenho,
                "drawingName": titulo(s.desenho.or(s.ultimo_desenho)),
                "paused": s.pausado,
                "waiting": s.esperando(),
                "following": app.agentes.seguindo.as_deref() == Some(s.id.as_str()),
                "running": s.comando_em_andamento(),
                "history": s.historico.iter().take(50).map(|a| json!({
                    "n": a.numero, "time": a.hora, "what": a.rotulo, "summary": a.resumo, "error": a.erro,
                    "drawing": a.desenho, "objects": a.objetos.len(),
                })).collect::<Vec<_>>(),
            })
        })
        .collect();
    json!({"connected": app.agentes.ligados(), "sessions": sessoes})
}

/// A identidade de um pedido de teste.
#[cfg(test)]
pub fn identidade(nome: &str) -> super::Identidade {
    super::Identidade { id: format!("teste-{nome}"), nome: nome.into(), declarada: true }
}
