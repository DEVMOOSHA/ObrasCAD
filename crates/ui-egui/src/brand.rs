//! A marca do Obras CAD: o nome, o id, o crédito e os links ficam todos aqui.
//!
//! O Obras CAD é o CADCraft (MIT OR Apache-2.0) com outra marca, feito para o Obras
//! (<https://obras.eng.br>). Os termos das marcas ArtCraft pedem que uma versão modificada não use
//! as marcas delas (era `docs/brand/LICENSE-brand.txt`, retirado neste fork) e permitem dizer, em
//! texto simples, de onde o programa vem: é o que o "Sobre" faz com [`BASED_ON`].
//!
//! Para atualizar do original sem conflito, o resto do código continua com os textos do CADCraft:
//! - a janela, o `app_id` e a pasta do eframe vêm de [`crate::os_window`], que usa [`APP_NAME`] e
//!   [`APP_ID`];
//! - a tradução ([`crate::i18n::tr`] e [`crate::i18n::tr_menu`]) passa cada texto por [`rebrand`],
//!   que troca o nome na hora de mostrar; as chaves dos catálogos não mudam;
//! - a pasta de configurações é [`PROFILE_FOLDER`] (`cadcraft_engine::settings_dir`), separada da de
//!   um CADCraft instalado no mesmo computador.
//!
//! Fora do Rust: `apps/cadcraft/build.rs` (dados do `.exe`), `packaging/obras/` (Mac e Windows) e
//! `apps/cadcraft-web/index.html` repetem o nome; mudou aqui, mude lá.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

/// O nome do programa, como aparece na janela, no menu do macOS e no "Sobre".
pub const APP_NAME: &str = "Obras CAD";

/// O id do aplicativo: pasta do eframe, `app_id` do Wayland e pacote do macOS.
pub const APP_ID: &str = "br.eng.obras.cad";

/// O fabricante, nos instaladores e nos dados do `.exe`.
pub const MANUFACTURER: &str = "Obras (obras.eng.br)";

/// O crédito, em texto simples: o Obras CAD é baseado no CADCraft, da equipe ArtCraft.
pub const BASED_ON: &str = "Baseado no CADCraft, da equipe ArtCraft.";

/// Onde está o código do original.
pub const UPSTREAM_URL: &str = "https://github.com/storytold/cadcraft";

/// O sistema de que o Obras CAD faz parte.
pub const SITE_URL: &str = "https://obras.eng.br";

/// A pasta de configurações (registros, salvamento automático, plotters): `Obras CAD` no macOS e
/// no Windows, `obras-cad` no Linux.
pub use cadcraft_engine::settings_dir::FOLDER as PROFILE_FOLDER;

/// O nome que o código do original usa e que a marca troca.
const UPSTREAM_NAME: &str = "CADCraft";

/// O que o canal de controle (e o MCP ligado à janela) responde enquanto a conta do Obras não libera o programa.
pub const BLOQUEADO: &str = "O Obras CAD está bloqueado: entre com a conta do Obras.";

/// O que a interface sabe da conta do Obras. O app desktop (crate `obras-conta`) atualiza a cada quadro; o web não tem
/// conta e fica com o padrão, liberado.
#[derive(Clone, Debug, Default)]
pub struct ContaObras {
    /// O programa está bloqueado até entrar com a conta do Obras: o canal de controle recusa os pedidos.
    pub bloqueado: bool,
    /// Quem entrou ("Nome · email"), para o menu Ajuda; `None` sem conta.
    pub rotulo: Option<String>,
    /// Ajuda ▸ Sair da conta do Obras foi escolhido: o app desktop sai da conta e limpa o pedido.
    pub sair_pedido: bool,
    /// O app desktop oferece os desenhos da obra (o menu Obras); o web não.
    pub desenhos: bool,
    /// De onde veio o desenho ativo ("arquivo.dxf — Obra 12/2026"), quando veio do Obras.
    pub origem: Option<String>,
    /// O que o menu Obras pediu; o app desktop atende e limpa.
    pub pedido: Option<PedidoObras>,
    /// A origem de cada aba que veio do Obras, pelo `uid` do desenho (os agentes a veem em `documents.list`).
    pub origens: std::collections::HashMap<u64, String>,
}

/// Os pedidos do menu Obras ao app desktop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PedidoObras {
    /// Obras ▸ Abrir desenho do Obras…
    Abrir,
    /// Obras ▸ Salvar revisão no Obras (desenho que veio do Obras).
    SalvarRevisao,
    /// Obras ▸ Levar camadas para o levantamento… (desenho que veio do Obras).
    Levantamento,
}

/// O menu Obras: (id, rótulo, pedido).
const MENU_OBRAS: [(&str, &str, PedidoObras); 3] = [
    ("ui.obras.abrir", "Abrir desenho do Obras…", PedidoObras::Abrir),
    ("ui.obras.revisao", "Salvar revisão no Obras", PedidoObras::SalvarRevisao),
    ("ui.obras.levantamento", "Levar camadas para o levantamento…", PedidoObras::Levantamento),
];

/// Um item do menu Obras (o menu nativo do Mac confere se está ativo com [`habilitado`]).
pub fn item_de_obras(id: &str) -> bool {
    MENU_OBRAS.iter().any(|(i, _, _)| *i == id)
}

/// O item do menu Obras pode ser usado agora: abrir, sempre; salvar e levar, só num desenho que veio do Obras.
pub fn habilitado(app: &crate::CadApp, id: &str) -> bool {
    match MENU_OBRAS.iter().find(|(i, _, _)| *i == id) {
        Some((_, _, PedidoObras::Abrir)) => app.obras.desenhos && !app.obras.bloqueado,
        Some(_) => app.obras.desenhos && !app.obras.bloqueado && app.obras.origem.is_some(),
        None => false,
    }
}

/// O item que mostra quem entrou (só leitura) e o que sai da conta.
const CONTA: &str = "ui.obras.conta";
const SAIR: &str = "ui.obras.sair";

/// Os itens de menu da conta do Obras (o menu nativo do Mac põe os seus no menu do app).
pub fn item_da_conta(id: &str) -> bool {
    id == CONTA || id == SAIR
}

/// Os comandos da conta, que só existem com a conta conectada, e os do menu Obras.
pub(crate) fn route(app: &mut crate::CadApp, id: &str) -> Option<Result<serde_json::Value, String>> {
    if let Some((_, _, pedido)) = MENU_OBRAS.iter().find(|(i, _, _)| *i == id).filter(|_| app.obras.desenhos) {
        if !habilitado(app, id) {
            return Some(Err("Este desenho não veio do Obras: abra-o em Obras ▸ Abrir desenho do Obras….".into()));
        }
        app.obras.pedido = Some(*pedido);
        return Some(Ok(serde_json::Value::Null));
    }
    match id {
        CONTA if app.obras.rotulo.is_some() => Some(Ok(serde_json::Value::Null)),
        SAIR if app.obras.rotulo.is_some() => {
            app.obras.sair_pedido = true;
            Some(Ok(serde_json::Value::Null))
        }
        _ => None,
    }
}

/// Ajuda ▸ "Conta do Obras: <quem>" e "Sair da conta do Obras", com a conta conectada; e o menu Obras, antes da Ajuda,
/// no app desktop.
pub(crate) fn menu(app: &crate::CadApp, menus: &mut Vec<(String, Vec<crate::menus::Entry>)>) {
    let item = |label: String, id: &str, enabled| crate::menus::Entry::Item { label, id: id.into(), shortcut: None, enabled };
    if app.obras.desenhos {
        let mut obras: Vec<crate::menus::Entry> = MENU_OBRAS.iter().map(|(id, rotulo, _)| item((*rotulo).into(), id, habilitado(app, id))).collect();
        obras.push(item("Agentes ligados…".into(), "ui.agentes", true));
        let antes_da_ajuda = menus.iter().position(|(m, _)| m == "Help").unwrap_or(menus.len());
        menus.insert(antes_da_ajuda, ("Obras".into(), obras));
    }
    let (Some(rotulo), Some((_, ajuda))) = (&app.obras.rotulo, menus.iter_mut().find(|(m, _)| m == "Help")) else { return };
    ajuda.push(item(format!("Conta do Obras: {rotulo}"), CONTA, false));
    ajuda.push(item("Sair da conta do Obras".into(), SAIR, true));
}

/// `text` com o nome do original trocado pelo do Obras CAD. Sem o nome, devolve o próprio texto;
/// com ele, uma cópia guardada uma vez só por texto (os textos da interface são poucos e fixos).
pub fn rebrand(text: &str) -> &str {
    if !text.contains(UPSTREAM_NAME) {
        return text;
    }
    static CACHE: OnceLock<Mutex<HashMap<String, &'static str>>> = OnceLock::new();
    let Ok(mut cache) = CACHE.get_or_init(Default::default).lock() else { return text };
    if let Some(done) = cache.get(text) {
        return done;
    }
    let done: &'static str = Box::leak(text.replace(UPSTREAM_NAME, APP_NAME).into_boxed_str());
    cache.insert(text.to_string(), done);
    done
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Bloqueado, o canal de controle (e o MCP ligado à janela) recusa os pedidos com a mensagem da marca; o ping responde.
    #[test]
    fn bloqueado_o_canal_de_controle_recusa() {
        let mut app = crate::CadApp::new(cadcraft_engine::Session::new(), crate::Services::default());
        let ctx = egui::Context::default();
        let pedir = |app: &mut crate::CadApp, metodo: &str| {
            let (pedido, _) = crate::ControlRequest::new(metodo, serde_json::json!({ "command": "line", "params": { "points": [[0, 0], [1, 1]] } }));
            match crate::control::handle(app, &ctx, &pedido) {
                crate::control::Outcome::Done(v) => v,
                crate::control::Outcome::Screenshot { .. } => serde_json::Value::Null,
            }
        };
        app.obras.bloqueado = true;
        let recusa = pedir(&mut app, "engine.execute");
        assert_eq!(recusa["error"], BLOQUEADO);
        assert_eq!(pedir(&mut app, "ping")["result"], "pong");
        app.obras.bloqueado = false;
        assert_eq!(pedir(&mut app, "engine.execute")["ok"], true);
    }

    /// O menu Obras só existe no app desktop; salvar e levar só valem num desenho que veio do Obras, e cada item vira o
    /// pedido que o app atende.
    #[test]
    fn o_menu_obras_pede_ao_app_e_respeita_a_origem() {
        let mut app = crate::CadApp::new(cadcraft_engine::Session::new(), crate::Services::default());
        assert!(!crate::menus::tree(&app).iter().any(|(m, _)| m == "Obras"), "o web não tem o menu Obras");
        app.obras.desenhos = true;
        let tree = crate::menus::tree(&app);
        let titulos: Vec<&str> = tree.iter().map(|(m, _)| m.as_str()).collect();
        let (obras, ajuda) = (titulos.iter().position(|m| *m == "Obras"), titulos.iter().position(|m| *m == "Help"));
        assert!(obras.is_some() && obras < ajuda, "{titulos:?}");
        assert!(app.run("ui.obras.revisao", serde_json::json!({})).is_err(), "sem origem, não há revisão");
        assert_eq!(app.obras.pedido, None);
        app.run("ui.obras.abrir", serde_json::json!({})).unwrap();
        assert_eq!(app.obras.pedido.take(), Some(PedidoObras::Abrir));
        app.obras.origem = Some("teste.dxf — Obra 1".into());
        app.run("ui.obras.levantamento", serde_json::json!({})).unwrap();
        assert_eq!(app.obras.pedido, Some(PedidoObras::Levantamento));
    }

    /// Com a conta conectada, Ajuda mostra quem entrou e o Sair pede a saída ao app; sem conta, nada disso existe.
    #[test]
    fn a_conta_aparece_na_ajuda_e_o_sair_chega_ao_app() {
        let mut app = crate::CadApp::new(cadcraft_engine::Session::new(), crate::Services::default());
        let ids = |app: &crate::CadApp| {
            crate::menus::tree(app)
                .into_iter()
                .filter(|(m, _)| m == "Help")
                .flat_map(|(_, e)| e)
                .filter_map(|e| match e {
                    crate::menus::Entry::Item { id, .. } => Some(id),
                    crate::menus::Entry::Sub { .. } => None,
                })
                .collect::<Vec<_>>()
        };
        assert!(!ids(&app).iter().any(|id| item_da_conta(id)));
        assert!(app.run(SAIR, serde_json::json!({})).is_err(), "sem conta, não há o que sair");
        app.obras.rotulo = Some("ZZ · zz@teste".into());
        assert!(ids(&app).iter().any(|id| id == SAIR));
        app.run(SAIR, serde_json::json!({})).unwrap();
        assert!(app.obras.sair_pedido);
    }

    /// A troca alcança os textos traduzidos e os do menu, e deixa em paz o que não tem o nome.
    #[test]
    fn rebrand_troca_o_nome_nas_traducoes_e_deixa_o_resto() {
        assert_eq!(rebrand("Quit CADCraft"), "Quit Obras CAD");
        assert_eq!(rebrand("Line"), "Line");
        assert!(!crate::i18n::tr("en", "About CADCraft").contains(UPSTREAM_NAME));
        assert!(!crate::i18n::tr("pt-BR", "About CADCraft").contains(UPSTREAM_NAME));
        assert!(!crate::i18n::tr_menu("pt-BR", "About CADCraft").contains(UPSTREAM_NAME));
    }
}
