//! Obras CAD: o estado de linha de comando de cada agente ligado ao app.
//!
//! O app guarda um [`ContextoComando`] por sessão de controle (cada agente) e troca com o da
//! sessão ([`Session::trocar_contexto`]) antes e depois de cada pedido: o comando em andamento, o
//! prompt e o que ele vai juntando (pontos, modo de seleção, último ponto, último comando) passam
//! a ser de cada um. Assim o `circle 0,0 5` de um agente não vira resposta ao LINE que outro agente
//! (ou o usuário) deixou esperando um ponto. O desenho em si continua compartilhado: o que um faz
//! no desenho o outro vê no pedido seguinte.

use cadcraft_doc::Handle;
use cadcraft_geom::Vec2;

use crate::{Origin, PendingWindow, Running, Session, pointmod, select, snap};

/// O que a linha de comando de uma sessão guarda entre um pedido e outro.
pub struct ContextoComando {
    running: Option<Running>,
    suspended: Option<Running>,
    command_origin: Origin,
    in_script: bool,
    program_input: bool,
    point_mods: Vec<pointmod::Frame>,
    select_mode: Option<select::SelectMode>,
    select_single: bool,
    pending_window: Option<PendingWindow>,
    last_point: Vec2,
    last_segment: Option<(Vec2, Vec2)>,
    last_polar: Option<(f64, f64)>,
    last_command: Option<String>,
    last_dim: Option<Handle>,
    pick_hint: Option<(Handle, Vec2)>,
    picked_viewport: Option<snap::ViewportPoint>,
    tracking: snap::tracking::Tracker,
}

impl Default for ContextoComando {
    /// A linha de comando parada, como a de um app recém-aberto.
    fn default() -> Self {
        Self {
            running: None,
            suspended: None,
            command_origin: Origin::Person,
            in_script: false,
            program_input: false,
            point_mods: Vec::new(),
            select_mode: None,
            select_single: false,
            pending_window: None,
            last_point: Vec2::ZERO,
            last_segment: None,
            last_polar: None,
            last_command: None,
            last_dim: None,
            pick_hint: None,
            picked_viewport: None,
            tracking: snap::tracking::Tracker::default(),
        }
    }
}

impl ContextoComando {
    /// A sessão deixou um comando esperando resposta (ele pertence ao desenho em que começou).
    pub fn comando_em_andamento(&self) -> bool {
        self.running.is_some() || self.suspended.is_some()
    }

    /// O id do comando em andamento, para mostrar na tela.
    pub fn comando(&self) -> Option<&str> {
        self.running.as_ref().map(|r| r.id.as_str())
    }

    /// Esquece o comando em andamento sem terminá-lo: o desenho em que ele começou foi fechado, e
    /// terminá-lo agora mexeria no desenho errado.
    pub fn descartar_comando(&mut self) {
        self.running = None;
        self.suspended = None;
        self.point_mods.clear();
        self.select_mode = None;
        self.select_single = false;
        self.pending_window = None;
        self.in_script = false;
        self.program_input = false;
    }
}

impl Session {
    /// Troca o estado de linha de comando da sessão com `outro`: antes de um pedido de um agente,
    /// entra o dele e o do usuário fica guardado em `outro`; depois do pedido, a mesma chamada
    /// devolve cada um ao seu lugar.
    pub fn trocar_contexto(&mut self, outro: &mut ContextoComando) {
        std::mem::swap(&mut self.running, &mut outro.running);
        std::mem::swap(&mut self.suspended, &mut outro.suspended);
        std::mem::swap(&mut self.command_origin, &mut outro.command_origin);
        std::mem::swap(&mut self.in_script, &mut outro.in_script);
        std::mem::swap(&mut self.program_input, &mut outro.program_input);
        std::mem::swap(&mut self.point_mods, &mut outro.point_mods);
        std::mem::swap(&mut self.select_mode, &mut outro.select_mode);
        std::mem::swap(&mut self.select_single, &mut outro.select_single);
        std::mem::swap(&mut self.pending_window, &mut outro.pending_window);
        std::mem::swap(&mut self.last_point, &mut outro.last_point);
        std::mem::swap(&mut self.last_segment, &mut outro.last_segment);
        std::mem::swap(&mut self.last_polar, &mut outro.last_polar);
        std::mem::swap(&mut self.last_command, &mut outro.last_command);
        std::mem::swap(&mut self.last_dim, &mut outro.last_dim);
        std::mem::swap(&mut self.pick_hint, &mut outro.pick_hint);
        std::mem::swap(&mut self.picked_viewport, &mut outro.picked_viewport);
        std::mem::swap(&mut self.tracking, &mut outro.tracking);
    }

    /// O índice do desenho de `uid` entre os abertos.
    pub fn indice_do_desenho(&self, uid: u64) -> Option<usize> {
        self.docs.iter().position(|d| d.uid == uid)
    }

    /// Põe à frente o desenho de `uid` só para o próximo pedido, sem cancelar comando nem marcar a
    /// troca: quem chama devolve a aba de antes logo depois ([`Session::trocar_contexto`] guarda o
    /// comando de cada um). `false` quando o desenho não está aberto.
    pub fn por_a_frente_por_um_pedido(&mut self, uid: u64) -> bool {
        match self.indice_do_desenho(uid) {
            Some(i) => {
                self.active = i;
                true
            }
            None => false,
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use serde_json::json;

    /// O LINE que um agente deixou esperando ponto não recebe o texto de outro: cada contexto
    /// guarda o seu, e o desenho mostra o que os dois fizeram.
    #[test]
    fn cada_contexto_guarda_o_seu_comando() {
        let mut s = Session::new();
        let mut outro = ContextoComando::default();
        s.cmdline("line 0,0").unwrap();
        assert!(s.running.is_some(), "o LINE espera o próximo ponto");
        s.trocar_contexto(&mut outro);
        assert!(s.running.is_none(), "o outro contexto começa parado");
        s.cmdline("circle 5,5 2").unwrap();
        assert!(s.running.is_none(), "o CIRCLE terminou no contexto dele");
        s.trocar_contexto(&mut outro);
        assert!(s.running.is_some(), "o LINE continua esperando");
        s.cmdline("10,0").unwrap();
        s.input(crate::Input::Enter).unwrap();
        let v = s.execute("drawing.inspect", &json!({})).unwrap();
        assert_eq!(v["counts"]["Line"], 1, "{v}");
        assert_eq!(v["counts"]["Circle"], 1, "{v}");
    }

    /// Um comando descartado some sem mexer no desenho.
    #[test]
    fn descartar_nao_mexe_no_desenho() {
        let mut s = Session::new();
        let mut ctx = ContextoComando::default();
        s.trocar_contexto(&mut ctx);
        s.cmdline("line 0,0 5,0").unwrap();
        s.trocar_contexto(&mut ctx);
        let antes = s.doc().unwrap().model.len();
        ctx.descartar_comando();
        assert!(!ctx.comando_em_andamento());
        assert_eq!(s.doc().unwrap().model.len(), antes);
    }
}
