//! O roteamento por sessão, a fila, a pausa, o desligar e o bloqueio.

use cadcraft_engine::Session;
use serde_json::{Value, json};

use super::despacho::{DESLIGADO, PAUSADO, identidade};
use crate::control::{ControlRequest, Outcome};
use crate::{CadApp, Services};

fn app() -> CadApp {
    CadApp::new(Session::new(), Services::default())
}

/// Um pedido da sessão `quem`, como o canal de controle o entrega.
fn pedir(app: &mut CadApp, quem: &str, metodo: &str, params: Value) -> Value {
    let (req, _reply) = ControlRequest::new(metodo, params);
    let req = req.com_sessao(identidade(quem));
    assert!(req.begin());
    match super::executar(app, &egui::Context::default(), &req) {
        Outcome::Done(v) => v,
        Outcome::Screenshot { .. } => Value::Null,
    }
}

fn executar(app: &mut CadApp, quem: &str, comando: &str, params: Value) -> Value {
    pedir(app, quem, "engine.execute", json!({"command": comando, "params": params}))
}

fn da_frente(app: &CadApp) -> u64 {
    app.session.state().map(|s| s.uid).unwrap_or_default()
}

/// Quantos objetos de cada tipo o desenho `uid` tem.
fn contagem(app: &CadApp, uid: u64, tipo: &str) -> usize {
    let d = app.session.docs.iter().find(|d| d.uid == uid).map(|d| d.doc.clone()).unwrap_or_default();
    d.model.iter().filter(|e| e.kind.type_name() == tipo).count()
}

/// Cada agente cria o seu desenho e desenha nele, alternando os pedidos: nada vaza de um para o
/// outro, nem para o desenho do usuário, e a aba do usuário não muda.
#[test]
fn cada_agente_no_seu_desenho() {
    let mut app = app();
    let usuario = da_frente(&app);
    let a = executar(&mut app, "A", "new", json!({}));
    let b = executar(&mut app, "B", "new", json!({}));
    let (da, db) = (a["result"]["drawing"]["id"].as_u64().unwrap(), b["result"]["drawing"]["id"].as_u64().unwrap());
    assert!(da != db && da != usuario && db != usuario, "{a} {b}");
    assert_eq!(da_frente(&app), usuario, "a aba do usuário não muda");
    for i in 0..3 {
        let y = f64::from(i);
        executar(&mut app, "A", "line", json!({"points": [[0.0, y], [10.0, y]]}));
        executar(&mut app, "B", "circle", json!({"center": [5.0, y], "radius": 1.0}));
    }
    assert_eq!(da_frente(&app), usuario, "a aba do usuário não muda");
    assert!(contagem(&app, da, "Line") > 0 && contagem(&app, da, "Circle") == 0, "só linhas no desenho de A");
    assert!(contagem(&app, db, "Circle") > 0 && contagem(&app, db, "Line") == 0, "só círculos no desenho de B");
    assert_eq!(contagem(&app, usuario, "Line") + contagem(&app, usuario, "Circle"), 0, "nada no desenho do usuário");
    // `inspect_drawing` de cada um vê só o seu.
    let ia = pedir(&mut app, "A", "drawing.inspect", json!({}));
    let ib = pedir(&mut app, "B", "drawing.inspect", json!({}));
    assert!(ia["result"]["counts"].get("Circle").is_none() && ib["result"]["counts"].get("Line").is_none(), "{ia} {ib}");
    let lista = pedir(&mut app, "A", "documents.list", json!({}));
    assert_eq!(lista["result"]["yours"], da, "{lista}");
}

/// O comando que o usuário deixou esperando um ponto não recebe o texto do agente; o do agente
/// roda no contexto dele, e o do usuário continua.
#[test]
fn o_prompt_do_usuario_nao_recebe_o_texto_do_agente() {
    let mut app = app();
    let usuario = da_frente(&app);
    assert!(app.cmdline("line 0,0").is_none());
    assert!(app.session.running.is_some(), "o LINE do usuário espera o próximo ponto");
    // Sem desenho próprio, o agente age na aba da frente (a do usuário).
    let r = pedir(&mut app, "A", "cmdline.input", json!({"text": "circle 5,5 2"}));
    assert!(r["result"]["error"].is_null(), "{r}");
    assert_eq!(contagem(&app, usuario, "Circle"), 1);
    assert!(app.session.running.as_ref().is_some_and(|r| r.id == "line"), "o LINE do usuário continua esperando");
    assert!(app.cmdline("10,0").is_none());
    assert_eq!(contagem(&app, usuario, "Line"), 1);
}

/// Dois agentes no mesmo desenho: um pedido por vez, e cada um vê o que o outro fez.
#[test]
fn dois_agentes_no_mesmo_desenho_um_por_vez() {
    let mut app = app();
    let a = executar(&mut app, "A", "new", json!({}));
    let id = a["result"]["drawing"]["id"].clone();
    let usar = pedir(&mut app, "B", "documents.use", json!({"id": id}));
    assert_eq!(usar["ok"], true, "{usar}");
    executar(&mut app, "A", "line", json!({"points": [[0.0, 0.0], [10.0, 0.0]]}));
    let vista_b = pedir(&mut app, "B", "drawing.inspect", json!({}));
    assert_eq!(vista_b["result"]["counts"]["Line"], 1, "B vê a linha de A: {vista_b}");
    executar(&mut app, "B", "circle", json!({"center": [0.0, 0.0], "radius": 2.0}));
    let vista_a = pedir(&mut app, "A", "drawing.inspect", json!({}));
    assert!(vista_a["result"]["counts"]["Line"] == 1 && vista_a["result"]["counts"]["Circle"] == 1, "A vê o círculo de B: {vista_a}");
}

/// A linha de comando mostra o nome do agente; o histórico diz o que mudou em português.
#[test]
fn historico_e_linha_de_comando_dizem_quem_fez_o_que() {
    let mut app = app();
    executar(&mut app, "A", "new", json!({}));
    let linhas_antes = app.session.log.len();
    executar(&mut app, "A", "layer.new", json!({"name": "EIXO", "current": true}));
    executar(&mut app, "A", "line", json!({"points": [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]}));
    let r = pedir(&mut app, "A", "cmdline.input", json!({"text": "circle 0,0 1"}));
    assert!(
        r["result"]["output"].as_array().is_some_and(|o| o.iter().all(|l| !l.as_str().unwrap_or("").starts_with('['))),
        "a resposta ao agente vem sem a marca: {r}"
    );
    let marcadas = app.session.log.iter().skip(linhas_antes).filter(|l| l.starts_with("[A #1]")).count();
    assert!(marcadas > 0, "{:?}", app.session.log);
    let s = app.agentes.sessao("teste-A").unwrap();
    let linhas = s.historico.iter().find(|a| a.rotulo == "line").unwrap();
    assert!(linhas.resumo.contains("criou 3 linhas na camada EIXO"), "{}", linhas.resumo);
    assert!(!linhas.objetos.is_empty());
}

/// Pausado, o pedido espera e não roda; solto, roda; esperando demais, volta "pausado".
#[test]
fn pausar_segura_e_depois_solta_ou_recusa() {
    let (tx, rx) = std::sync::mpsc::channel();
    let mut app = app().with_control(rx);
    let ctx = egui::Context::default();
    crate::framework::install_headless(&ctx);
    let usuario = da_frente(&app);
    pedir(&mut app, "A", "drawing.inspect", json!({}));
    app.run("ui.agentes.pausar", json!({"session": "teste-A", "paused": true})).unwrap();
    let enviar = |tx: &std::sync::mpsc::Sender<ControlRequest>, raio: f64| {
        let (req, reply) = ControlRequest::new("engine.execute", json!({"command": "circle", "params": {"center": [0, 0], "radius": raio}}));
        tx.send(req.com_sessao(identidade("A"))).unwrap();
        reply
    };
    let reply = enviar(&tx, 1.0);
    app.logic(&ctx);
    assert!(reply.try_reply().is_none(), "pausado, o pedido espera");
    assert_eq!(contagem(&app, usuario, "Circle"), 0);
    app.run("ui.agentes.pausar", json!({"session": "teste-A", "paused": false})).unwrap();
    app.logic(&ctx);
    assert_eq!(reply.try_reply().map(|r| r["ok"].clone()), Some(json!(true)), "solto, roda");
    assert_eq!(contagem(&app, usuario, "Circle"), 1);
    // Esperando mais que o limite, volta "pausado" sem rodar.
    app.agentes.espera_pausado_ms = 0.0;
    app.run("ui.agentes.pausar", json!({"session": "teste-A", "paused": true})).unwrap();
    let reply = enviar(&tx, 2.0);
    app.logic(&ctx);
    app.logic(&ctx);
    let r = reply.try_reply().unwrap_or_default();
    assert_eq!((r["ok"].clone(), r["error"].clone(), r["state"].clone()), (json!(false), json!(PAUSADO), json!("not-run")), "{r}");
    assert_eq!(contagem(&app, usuario, "Circle"), 1, "não rodou");
}

/// Desligado, o agente é recusado; os outros seguem.
#[test]
fn desligar_recusa_so_aquele_agente() {
    let mut app = app();
    pedir(&mut app, "A", "drawing.inspect", json!({}));
    app.run("ui.agentes.desligar", json!({"session": "A #1"})).unwrap();
    let r = executar(&mut app, "A", "circle", json!({"center": [0, 0], "radius": 1}));
    assert_eq!(r["error"], DESLIGADO, "{r}");
    let r = executar(&mut app, "B", "circle", json!({"center": [0, 0], "radius": 1}));
    assert_eq!(r["ok"], true, "{r}");
}

/// Sem a conta do Obras, tudo segue recusado, também os métodos novos.
#[test]
fn bloqueado_tudo_continua_recusado() {
    let mut app = app();
    app.obras.bloqueado = true;
    for (metodo, params) in [("engine.execute", json!({"command": "new"})), ("documents.list", json!({})), ("documents.use", json!({"id": 1}))] {
        let r = pedir(&mut app, "A", metodo, params);
        assert_eq!(r["error"], crate::brand::BLOQUEADO, "{metodo}: {r}");
    }
    assert_eq!(app.session.docs.len(), 1, "nada foi criado");
}

/// Um desenho fechado pelo usuário: o próximo pedido do agente avisa, em vez de agir na aba da frente.
#[test]
fn desenho_fechado_avisa_o_agente() {
    let mut app = app();
    let usuario = da_frente(&app);
    let a = executar(&mut app, "A", "new", json!({}));
    let id = a["result"]["drawing"]["id"].as_u64().unwrap();
    let i = app.session.indice_do_desenho(id).unwrap();
    app.run("close", json!({"index": i})).unwrap();
    let r = executar(&mut app, "A", "circle", json!({"center": [0, 0], "radius": 1}));
    assert_eq!(r["ok"], false, "{r}");
    assert_eq!(contagem(&app, usuario, "Circle"), 0, "nada caiu no desenho do usuário");
}
