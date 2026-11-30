//! Os agentes na tela: o painel Agentes, "N agentes ligados" na barra de status, o selo na aba e
//! o realce do que o agente acabou de fazer.

use std::time::Duration;

use egui::{Color32, Rect, RichText, Sense, Stroke, pos2, vec2};
use serde_json::json;

use super::{Situacao, cor};
use crate::CadApp;
use crate::theme::Tokens;

/// Por quanto tempo o que o agente fez fica realçado no desenho.
const REALCE_MS: f64 = 5_000.0;
/// Quantos objetos de uma ação o realce contorna.
const REALCE_OBJETOS: usize = 400;
/// Quantas ações o painel mostra por agente.
const PAINEL_ACOES: usize = 40;

/// A cor da situação de uma sessão.
fn cor_situacao(t: &Tokens, s: Situacao, propria: Color32) -> Color32 {
    match s {
        Situacao::Trabalhando => propria,
        Situacao::Erro => t.warn,
        Situacao::Pausado | Situacao::Desligado | Situacao::Saiu => t.text_faint,
        Situacao::Ocioso => t.text_dim,
    }
}

/// "N agentes ligados" na barra de status, à esquerda de `right`; abre o painel. Devolve onde o
/// próximo item termina.
pub fn status(app: &mut CadApp, ui: &mut egui::Ui, right: f32, cy: f32) -> f32 {
    if app.agentes.sessoes().is_empty() {
        return right;
    }
    let t = Tokens::get();
    let n = app.agentes.ligados();
    let texto = match n {
        0 => "nenhum agente ligado".to_string(),
        1 => "1 agente ligado".to_string(),
        n => format!("{n} agentes ligados"),
    };
    let agora = crate::now_ms();
    let trabalhando = app.agentes.sessoes().iter().any(|s| app.agentes.situacao(s, agora) == Situacao::Trabalhando);
    let p = ui.painter().clone();
    let g = p.layout_no_wrap(texto.clone(), crate::theme::small(), t.text);
    let w = g.size().x + 26.0;
    let r = Rect::from_min_size(pos2(right - w, cy - 9.0), vec2(w, 18.0));
    let resp = ui.interact(r, ui.scope_id().with("agentes_status"), Sense::click());
    p.rect_filled(r, 3.0, if resp.hovered() { t.control_hover } else { t.control.gamma_multiply(0.5) });
    let ponto = if trabalhando {
        t.accent
    } else if n > 0 {
        t.text_dim
    } else {
        t.text_faint
    };
    p.circle_filled(pos2(r.left() + 9.0, r.center().y), 3.5, ponto);
    p.galley(pos2(r.left() + 17.0, r.center().y - g.size().y / 2.0), g, t.text);
    crate::icons::describe_control(ui, &resp, &texto, None, false);
    if resp.on_hover_text("Abre o painel Agentes").clicked() {
        let _ = app.run("ui.agentes", json!({}));
    }
    if trabalhando {
        ui.ctx().request_repaint_after(Duration::from_millis(500));
    }
    r.left() - 8.0
}

/// O selo de cada agente que trabalha agora no desenho da aba (`uid`), no canto da aba `rect`.
pub fn selo_da_aba(app: &CadApp, ui: &egui::Ui, uid: u64, rect: Rect) {
    let agora = crate::now_ms();
    let quem = app.agentes.trabalhando_em(uid, agora);
    if quem.is_empty() {
        return;
    }
    let p = ui.painter();
    let mut x = rect.right() - 26.0;
    for s in quem.iter().take(3) {
        let c = cor(s.numero);
        // Uma faixa na base da aba e um ponto com borda: a cor não é o único sinal (a dica diz quem).
        p.hline(rect.x_range().shrink(2.0), rect.bottom() - 1.5, Stroke::new(2.0, c));
        let centro = pos2(x, rect.top() + 6.0);
        p.circle_filled(centro, 4.0, c);
        p.circle_stroke(centro, 4.0, Stroke::new(1.0, Tokens::get().chrome_dark));
        let area = Rect::from_center_size(centro, vec2(10.0, 10.0));
        let resp = ui.interact(area, ui.scope_id().with(("agente_na_aba", uid, s.numero)), Sense::hover());
        let dica = format!("{} está trabalhando neste desenho", s.rotulo());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &dica));
        resp.on_hover_text(dica);
        x -= 11.0;
    }
    ui.ctx().request_repaint_after(Duration::from_millis(500));
}

/// O realce no desenho: contorno na cor do agente em volta do que ele criou ou mudou há pouco, e
/// uma etiqueta com o nome dele perto da última ação. Só no desenho à frente, no espaço modelo.
pub fn realce(app: &CadApp, ui: &egui::Ui) {
    let (Some(xf), Ok(st)) = (app.canvas.xf, app.session.state()) else { return };
    if app.ui.start_tab || !matches!(st.space, cadcraft_doc::Space::Model) {
        return;
    }
    let agora = crate::now_ms();
    let d = &st.doc;
    let painter = ui.painter_at(xf.rect);
    let mut animando = false;
    for s in app.agentes.sessoes() {
        let c = cor(s.numero);
        let recentes = s.historico.iter().take_while(|a| agora - a.em < REALCE_MS).filter(|a| a.desenho == Some(st.uid) && !a.objetos.is_empty());
        let mut etiqueta: Option<Rect> = None;
        for a in recentes {
            animando = true;
            let forca = (1.0 - ((agora - a.em) / REALCE_MS) as f32).clamp(0.15, 1.0);
            let traco = Stroke::new(2.0, c.gamma_multiply(forca));
            let mut uniao: Option<Rect> = None;
            for h in a.objetos.iter().take(REALCE_OBJETOS) {
                let Some(e) = d.model.get(*h) else { continue };
                let b = cadcraft_doc::entity_bounds(d, e, 2);
                if b.is_empty() {
                    continue;
                }
                let r = Rect::from_two_pos(xf.to_screen(b.min), xf.to_screen(b.max)).expand(4.0);
                painter.rect_stroke(r, 3.0, traco, egui::StrokeKind::Outside);
                uniao = Some(uniao.map_or(r, |u| u.union(r)));
            }
            // A etiqueta vai na ação mais nova (a primeira).
            if etiqueta.is_none() {
                etiqueta = uniao;
            }
        }
        if let Some(r) = etiqueta {
            let nome = s.rotulo();
            let g = painter.layout_no_wrap(nome, crate::theme::small(), Color32::BLACK);
            let caixa = Rect::from_min_size(pos2(r.left(), r.top() - g.size().y - 6.0), g.size() + vec2(10.0, 4.0));
            painter.rect_filled(caixa, 3.0, c);
            painter.galley(caixa.min + vec2(5.0, 2.0), g, Color32::BLACK);
        }
    }
    if animando {
        ui.ctx().request_repaint_after(Duration::from_millis(100));
    }
}

/// O corpo do painel Agentes.
pub fn painel(app: &mut CadApp, ui: &mut egui::Ui) {
    let t = Tokens::get();
    let agora = crate::now_ms();
    egui::ScrollArea::vertical().id_salt("dock-agentes").auto_shrink([false, false]).show(ui, |ui| {
        ui.add_space(6.0);
        if app.agentes.sessoes().is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.add_space(8.0);
                ui.label(
                    RichText::new(
                        "Nenhum agente ligado. Ligue o Claude ao Obras CAD pelo MCP (cadcraft-cli mcp --connect 127.0.0.1:PORTA): veja docs/obras/agentes.md.",
                    )
                    .color(t.text_dim),
                );
            });
            return;
        }
        let mut comando: Option<(&'static str, serde_json::Value)> = None;
        let titulo = |app: &CadApp, uid: Option<u64>| uid.and_then(|u| app.session.docs.iter().find(|d| d.uid == u)).map(|d| d.title.clone());
        for s in app.agentes.sessoes() {
            let situacao = app.agentes.situacao(s, agora);
            let c = cor(s.numero);
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                let (r, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
                ui.painter().circle_filled(r.center(), 5.0, c);
                ui.label(RichText::new(s.rotulo()).strong().color(t.text));
                ui.label(RichText::new(situacao.texto()).color(cor_situacao(&t, situacao, c)));
            });
            ui.horizontal_wrapped(|ui| {
                ui.add_space(26.0);
                let desenho = match (titulo(app, s.desenho), titulo(app, s.ultimo_desenho)) {
                    (Some(d), _) => format!("Desenho: {d}"),
                    (None, Some(d)) => format!("Na aba da frente (último: {d})"),
                    (None, None) => "Na aba da frente".to_string(),
                };
                ui.label(RichText::new(desenho).color(t.text_dim));
                if let Some(cmd) = s.comando_em_andamento() {
                    ui.label(RichText::new(format!("· {} esperando resposta", cmd.to_uppercase())).color(t.text_dim));
                }
                if s.esperando() > 0 {
                    ui.label(RichText::new(format!("· {} pedido(s) esperando", s.esperando())).color(t.warn));
                }
            });
            ui.horizontal(|ui| {
                ui.add_space(26.0);
                let sid = json!(s.id);
                if s.desligado {
                    if ui.button("Religar").on_hover_text("Volta a aceitar os pedidos deste agente").clicked() {
                        comando = Some(("ui.agentes.desligar", json!({"session": sid, "off": false})));
                    }
                } else {
                    let pausa = if s.pausado { "Continuar" } else { "Pausar" };
                    let dica = if s.pausado {
                        "Os pedidos que esperam rodam agora"
                    } else {
                        "Os próximos pedidos deste agente esperam; depois de 20 s voltam \"pausado pelo usuário\""
                    };
                    if ui.button(pausa).on_hover_text(dica).clicked() {
                        comando = Some(("ui.agentes.pausar", json!({"session": sid, "paused": !s.pausado})));
                    }
                    let seguindo = app.agentes.seguindo.as_deref() == Some(s.id.as_str());
                    let rotulo = if seguindo { "Parar de seguir" } else { "Seguir" };
                    if ui.add(egui::Button::new(rotulo).selected(seguindo)).on_hover_text("A sua aba acompanha o desenho em que este agente trabalha").clicked() {
                        comando = Some(("ui.agentes.seguir", if seguindo { json!({"session": null}) } else { json!({"session": sid}) }));
                    }
                    if ui.button("Desligar este agente").on_hover_text("Fecha a conexão e recusa os próximos pedidos dele").clicked() {
                        comando = Some(("ui.agentes.desligar", json!({"session": sid, "off": true})));
                    }
                }
            });
            ui.add_space(2.0);
            let id_historico = ui.make_persistent_id(("agentes-historico", s.numero));
            egui::CollapsingHeader::new(RichText::new(format!("Histórico ({})", s.historico.len())).color(t.text_dim))
                .id_salt(id_historico)
                .default_open(true)
                .show(ui, |ui| {
                    for a in s.historico.iter().take(PAINEL_ACOES) {
                        let leitura = a.resumo.starts_with("consultou");
                        let cor_texto = if a.erro {
                            t.warn
                        } else if leitura {
                            t.text_dim
                        } else {
                            t.text
                        };
                        let linha = RichText::new(format!("{}  {} — {}", a.hora, a.rotulo, a.resumo)).color(cor_texto).size(crate::theme::small().size);
                        let linha = if a.erro { linha.strong() } else { linha };
                        if a.objetos.is_empty() {
                            ui.add(egui::Label::new(linha).wrap());
                        } else if ui
                            .add(egui::Label::new(linha).wrap().sense(Sense::click()))
                            .on_hover_text("Seleciona e enquadra os objetos desta ação")
                            .clicked()
                        {
                            comando = Some(("ui.agentes.mostrar", json!({"session": s.id, "action": a.numero})));
                        }
                    }
                });
            ui.separator();
        }
        if let Some((id, p)) = comando
            && let Err(e) = app.run(id, p)
        {
            app.set_status(e);
        }
    });
    if app.agentes.sessoes().iter().any(|s| app.agentes.situacao(s, agora) == Situacao::Trabalhando) {
        ui.ctx().request_repaint_after(Duration::from_millis(500));
    }
}
