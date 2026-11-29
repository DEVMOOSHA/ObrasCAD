//! Obras CAD: a conta do Obras no app desktop (crate `obras-conta`), no modelo do InfraObras.
//!
//! O programa só funciona com uma conta do Obras. Até a conta liberar, a janela mostra só a tela de entrada
//! ([`ContaObras::tela_de_bloqueio`]) e nada chega ao desenho: nem teclado e cliques (a interface do CAD não é
//! desenhada), nem o menu nativo do Mac, nem o canal de controle e o MCP ligado à janela (`brand::BLOQUEADO`).
//! Liberado, a Ajuda (no Mac, o menu do app) mostra quem entrou e o Sair, e um aviso discreto conta quando há versão
//! nova no Obras. Nos builds de desenvolvimento, `OBRAS_CONTA_TESTE=1` pula a trava (nunca no release).

use std::path::PathBuf;

use cadcraft_ui_egui::CadApp;
use cadcraft_ui_egui::brand::APP_NAME;
use egui::{Align2, Color32, RichText, Stroke, vec2};
use obras_conta::{Ajustes, EmSegundoPlano, Painel, Situacao};

/// A porta do retorno do login neste computador (InfraObras 53741, Obras CAD 53742, BIMObras 53743).
const PORTA: u16 = 53742;

// As cores da tela de entrada: as do InfraObras, como na prévia aprovada.
const FUNDO: Color32 = Color32::from_rgb(0x12, 0x16, 0x1c);
const CARTAO: Color32 = Color32::from_rgb(0x1d, 0x22, 0x29);
const BORDA: Color32 = Color32::from_rgb(0x39, 0x41, 0x4c);
const LARANJA: Color32 = Color32::from_rgb(0xE0, 0x7B, 0x39);
const TEXTO: Color32 = Color32::from_rgb(0xe6, 0xe8, 0xeb);
const TEXTO_FRACO: Color32 = Color32::from_rgb(0xa9, 0xb1, 0xbb);
const AMBAR_FUNDO: Color32 = Color32::from_rgb(0x3b, 0x2d, 0x17);
const AMBAR_BORDA: Color32 = Color32::from_rgb(0x8c, 0x68, 0x2b);
const AMBAR_TEXTO: Color32 = Color32::from_rgb(0xf6, 0xd8, 0x96);

/// A largura do texto do cartão.
const LARGURA: f32 = 460.0;

pub struct ContaObras {
    conta: EmSegundoPlano,
    /// A pessoa clicou em Entrar: enquanto a conta estiver ocupada, é o navegador que ela espera.
    entrando: bool,
    /// A conta já ficou ocupada depois do clique (o pedido chega à thread da conta um instante depois).
    entrando_visto: bool,
    /// O aviso de versão nova foi fechado nesta sessão.
    aviso_fechado: bool,
    icone: Option<egui::TextureHandle>,
}

impl ContaObras {
    /// Abre a conta (o cofre do sistema e `conta-obras.json` em `pasta`) e confere no Obras em segundo plano.
    pub fn iniciar(ctx: &egui::Context, pasta: PathBuf) -> ContaObras {
        let repintar = ctx.clone();
        let conta = EmSegundoPlano::iniciar(
            Ajustes {
                app: "obras-cad",
                nome: APP_NAME,
                versao: env!("CARGO_PKG_VERSION"),
                // O número do build do GitHub Actions (obras-build.yml), para o aviso de versão nova.
                build: obras_conta::build_da_compilacao(option_env!("OBRAS_BUILD")),
                servidor: obras_conta::servidor(),
                porta: PORTA,
                pasta,
            },
            Box::new(move || repintar.request_repaint()),
        );
        ContaObras { conta, entrando: false, entrando_visto: false, aviso_fechado: false, icone: None }
    }

    pub fn liberado(&self) -> bool {
        self.conta.liberado()
    }

    /// Outro acesso à mesma conta, para os desenhos da obra (`desenhos_obra`).
    pub fn conta(&self) -> EmSegundoPlano {
        self.conta.clone()
    }

    /// Uma vez por quadro, antes de tudo: passa a situação ao `CadApp` (o canal de controle e a Ajuda leem dela) e atende
    /// o Sair escolhido no menu.
    pub fn sincronizar(&mut self, cad: &mut CadApp) {
        if std::mem::take(&mut cad.obras.sair_pedido) {
            self.conta.sair();
        }
        let painel = self.conta.painel();
        cad.obras.bloqueado = !painel.situacao.liberado();
        cad.obras.rotulo = match &painel.situacao {
            Situacao::Liberado { usuario: Some(u), .. } => Some(u.rotulo()),
            Situacao::Liberado { usuario: None, .. } => Some("modo de teste (OBRAS_CONTA_TESTE)".into()),
            Situacao::Bloqueado { .. } => None,
        };
        if self.entrando && painel.ocupado {
            self.entrando_visto = true;
        } else if self.entrando && self.entrando_visto {
            self.entrando = false;
        }
    }

    fn icone(&mut self, ctx: &egui::Context) -> Option<egui::TextureId> {
        if self.icone.is_none() {
            let png = include_bytes!("../../../assets/app-icon/cadcraft-256.png");
            if let Ok(img) = image::load_from_memory(png) {
                let img = img.to_rgba8();
                let cor = egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw());
                self.icone = Some(ctx.load_texture("obras-cad-icone", cor, egui::TextureOptions::LINEAR));
            }
        }
        self.icone.as_ref().map(egui::TextureHandle::id)
    }

    /// A janela inteira enquanto o programa está bloqueado. `barra_de_titulo`: no Mac o programa desenha a própria barra
    /// de título (os botões da janela ficam por cima dela), que aqui mostra o nome e move a janela.
    pub fn tela_de_bloqueio(&mut self, ui: &mut egui::Ui, barra_de_titulo: bool) {
        let ctx = ui.ctx().clone();
        let painel = self.conta.painel();
        let icone = self.icone(&ctx);
        // A janela inteira, de borda a borda, no fundo escuro.
        ctx.layer_painter(egui::LayerId::background()).rect_filled(ctx.content_rect(), 0.0, FUNDO);
        egui::CentralPanel::default().frame(egui::Frame::NONE.fill(FUNDO)).show(ui, |ui| {
            if barra_de_titulo {
                let r = ui.max_rect();
                let barra = egui::Rect::from_min_size(r.min, vec2(r.width(), 28.0));
                if ui.interact(barra, egui::Id::unique("obras-barra"), egui::Sense::drag()).drag_started() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                }
                ui.painter().text(barra.center(), Align2::CENTER_CENTER, APP_NAME, egui::FontId::proportional(13.0), TEXTO_FRACO);
            }
        });
        egui::Area::new(egui::Id::unique("obras-conta-entrada")).anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0)).show(&ctx, |ui| {
            egui::Frame::new().fill(CARTAO).stroke(Stroke::new(1.0, BORDA)).corner_radius(12.0).inner_margin(egui::Margin::symmetric(44, 36)).show(
                ui,
                |ui| {
                    ui.set_width(LARGURA);
                    ui.vertical_centered(|ui| self.cartao(ui, &painel, icone));
                },
            );
        });
    }

    fn cartao(&mut self, ui: &mut egui::Ui, painel: &Painel, icone: Option<egui::TextureId>) {
        if let Some(icone) = icone {
            ui.add(egui::Image::new((icone, vec2(96.0, 96.0))));
            ui.add_space(14.0);
        }
        ui.label(RichText::new(APP_NAME).size(30.0).strong().color(Color32::WHITE));
        ui.add_space(8.0);
        ui.label(explicacao());
        ui.add_space(16.0);
        if let Some(mensagem) = &painel.mensagem {
            egui::Frame::new()
                .fill(AMBAR_FUNDO)
                .stroke(Stroke::new(1.0, AMBAR_BORDA))
                .corner_radius(6.0)
                .inner_margin(egui::Margin::symmetric(14, 10))
                .show(ui, |ui| {
                    ui.set_width(LARGURA - 28.0);
                    ui.label(RichText::new(mensagem).size(14.0).color(AMBAR_TEXTO));
                });
            ui.add_space(14.0);
        }
        let aguardando = self.entrando && painel.ocupado;
        let texto = if aguardando {
            "Aguardando o login no navegador…"
        } else if painel.ocupado {
            "Conferindo a conta no Obras…"
        } else {
            "Entrar com a conta do Obras"
        };
        let entrar = egui::Button::new(RichText::new(texto).size(16.0).strong().color(Color32::WHITE))
            .fill(LARANJA)
            .corner_radius(6.0)
            .min_size(vec2(300.0, 40.0));
        if ui.add_enabled(!painel.ocupado, entrar).clicked() {
            self.entrando = true;
            self.entrando_visto = false;
            self.conta.entrar();
        }
        if aguardando {
            ui.add_space(8.0);
            let cancelar = egui::Button::new(RichText::new("Cancelar").size(14.0).color(TEXTO))
                .fill(Color32::TRANSPARENT)
                .stroke(Stroke::new(1.0, BORDA))
                .corner_radius(6.0)
                .min_size(vec2(140.0, 32.0));
            if ui.add(cancelar).clicked() {
                self.conta.cancelar_login();
            }
        }
        ui.add_space(10.0);
        let conferir = egui::Button::new(RichText::new("Já entrei – conferir de novo").size(14.0).color(TEXTO))
            .fill(Color32::TRANSPARENT)
            .stroke(Stroke::new(1.0, BORDA))
            .corner_radius(6.0)
            .min_size(vec2(240.0, 34.0));
        if ui.add_enabled(!painel.ocupado, conferir).clicked() {
            self.conta.conferir();
        }
        if let Situacao::Bloqueado { ultima_conta: Some(u), .. } = &painel.situacao {
            ui.add_space(14.0);
            ui.label(RichText::new(format!("Última conta: {}", u.rotulo())).size(14.0).color(TEXTO_FRACO));
        }
        ui.add_space(14.0);
        ui.label(
            RichText::new("Sem internet o programa continua liberado por até 7 dias depois da última conferência.").size(13.0).color(TEXTO_FRACO),
        );
    }

    /// Com o programa liberado: o aviso discreto de versão nova no Obras, no canto de baixo.
    pub fn aviso_de_versao(&mut self, ctx: &egui::Context) {
        if self.aviso_fechado {
            return;
        }
        let Some(nova) = self.conta.painel().versao_nova else { return };
        egui::Area::new(egui::Id::unique("obras-versao-nova")).anchor(Align2::RIGHT_BOTTOM, vec2(-16.0, -44.0)).order(egui::Order::Foreground).show(
            ctx,
            |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(format!("Nova versão do {APP_NAME} no Obras: {} —", nova.versao));
                        if ui.link("Baixar").clicked() {
                            let _ = obras_conta::abrir_no_navegador(&nova.pagina);
                        }
                        if ui.small_button("×").on_hover_text("Fechar o aviso").clicked() {
                            self.aviso_fechado = true;
                        }
                    });
                });
            },
        );
    }
}

/// "O uso do programa é liberado pela sua conta do **Obras** (obras.eng.br). O navegador abre a tela de login; depois
/// volte para cá.", centrado, com "Obras" em destaque.
fn explicacao() -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob {
        halign: egui::Align::Center,
        wrap: egui::text::TextWrapping { max_width: LARGURA, ..Default::default() },
        ..Default::default()
    };
    let fonte = egui::FontId::proportional(16.0);
    let parte = |job: &mut egui::text::LayoutJob, texto: &str, cor: Color32| {
        job.append(texto, 0.0, egui::TextFormat { font_id: fonte.clone(), color: cor, line_height: Some(24.0), ..Default::default() });
    };
    parte(&mut job, "O uso do programa é liberado pela sua conta do ", TEXTO_FRACO);
    parte(&mut job, "Obras", Color32::WHITE);
    parte(&mut job, " (obras.eng.br).\nO navegador abre a tela de login; depois volte para cá.", TEXTO_FRACO);
    job
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::time::{Duration, Instant};

    use cadcraft_engine::Session;
    use cadcraft_ui_egui::{CadApp, Services};
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

    use super::ContaObras;

    /// O app desktop em miniatura: a conta antes de tudo, a tela de entrada enquanto bloqueado, o CAD quando liberado.
    struct Janela {
        cad: CadApp,
        conta: ContaObras,
    }

    impl Janela {
        fn quadro(&mut self, ui: &mut egui::Ui) {
            let ctx = ui.ctx().clone();
            self.conta.sincronizar(&mut self.cad);
            self.cad.logic(&ctx);
            if self.conta.liberado() {
                self.cad.ui(ui);
                self.conta.aviso_de_versao(&ctx);
            } else {
                self.conta.tela_de_bloqueio(ui, false);
            }
        }
    }

    /// Roda quadros até `pronto`, esperando a conta (que trabalha numa thread própria e fala com o Obras).
    fn esperar(h: &mut Harness<'_, Janela>, limite: Duration, pronto: impl Fn(&Janela) -> bool) -> bool {
        let inicio = Instant::now();
        while inicio.elapsed() < limite {
            h.run_steps(2);
            if pronto(h.state()) {
                h.run_steps(3);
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

    /// De ponta a ponta contra um Obras de verdade: bloqueado, "aguardando" o navegador, liberado com a conta na Ajuda,
    /// e de novo bloqueado depois de Sair, lembrando a última conta. Não roda no CI: precisa do Obras
    /// (`OBRAS_SERVIDOR=http://localhost:4471`) e de um programa no papel do navegador (`OBRAS_NAVEGADOR`, o script da
    /// ZZ TESTE), e usa o cofre do sistema. Com `OBRAS_CAPTURAS=<pasta>`, grava uma imagem de cada passo.
    ///
    /// `OBRAS_SERVIDOR=… OBRAS_NAVEGADOR=… cargo test -p cadcraft conta_obras -- --ignored`
    #[test]
    #[ignore = "precisa do Obras (OBRAS_SERVIDOR) e do navegador de teste (OBRAS_NAVEGADOR)"]
    fn entrar_e_sair_com_a_conta_do_obras() {
        let capturas = std::env::var_os("OBRAS_CAPTURAS").map(PathBuf::from);
        let pasta = std::env::temp_dir().join(format!("obras-cad-conta-teste-{}", std::process::id()));
        let mut cad = CadApp::new(Session::new(), Services::default());
        cad.system_languages = vec!["pt-BR".into()];
        cad.ui.in_window_menu = true;
        cad.ui.start_tab = false;
        cad.run("ui.sample", serde_json::json!({})).unwrap();
        let conta = ContaObras::iniciar(&egui::Context::default(), pasta.clone());
        let mut h = Harness::builder()
            .with_context_setup(cadcraft_ui_egui::framework::install_headless)
            .with_size(egui::vec2(1280.0, 800.0))
            .with_pixels_per_point(2.0)
            .wgpu()
            .build_ui_state(|ui, janela: &mut Janela| janela.quadro(ui), Janela { cad, conta });
        h.set_render_cursor(false);
        let capturas = capturas.as_deref();

        // 1. Sem conta: só a tela de entrada, e o canal de controle recusa.
        assert!(esperar(&mut h, Duration::from_secs(60), |j| !j.conta.conta.painel().ocupado));
        assert!(h.state().cad.obras.bloqueado);
        h.get_by_label("Entrar com a conta do Obras");
        capturar(&mut h, capturas, "c1-05-conta-bloqueado.png");

        // 2. Entrar: o navegador (de teste) abre e o botão espera por ele.
        h.get_by_label("Entrar com a conta do Obras").click();
        assert!(esperar(&mut h, Duration::from_secs(10), |j| j.conta.entrando && j.conta.conta.painel().ocupado));
        h.get_by_label("Aguardando o login no navegador…");
        h.get_by_label("Cancelar");
        capturar(&mut h, capturas, "c1-06-conta-aguardando.png");

        // 3. A ZZ TESTE autoriza no "navegador": liberado, com a conta e o Sair na Ajuda.
        assert!(esperar(&mut h, Duration::from_secs(180), |j| j.conta.liberado() && !j.conta.conta.painel().ocupado), "o login não liberou");
        let rotulo = h.state().cad.obras.rotulo.clone().unwrap_or_default();
        assert!(rotulo.contains('@'), "{rotulo}");
        // "Ajuda" é também o botão "?" da barra de ferramentas; o menu fica logo abaixo dela.
        let ajuda = h.query_all_by_label("Ajuda").max_by(|a, b| a.rect().min.y.total_cmp(&b.rect().min.y));
        ajuda.expect("o menu Ajuda").click();
        h.run_steps(4);
        h.get_by_label(&format!("Conta do Obras: {rotulo}"));
        capturar(&mut h, capturas, "c1-07-conta-liberado-menu.png");

        // 4. Sair: bloqueado de novo, lembrando a última conta.
        h.get_by_label("Sair da conta do Obras").click();
        assert!(esperar(&mut h, Duration::from_secs(30), |j| !j.conta.liberado() && !j.conta.conta.painel().ocupado));
        assert!(h.state().cad.obras.bloqueado);
        h.get_by_label(&format!("Última conta: {rotulo}"));
        capturar(&mut h, capturas, "c1-08-conta-saiu.png");
        let _ = std::fs::remove_dir_all(&pasta);
    }
}
