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
