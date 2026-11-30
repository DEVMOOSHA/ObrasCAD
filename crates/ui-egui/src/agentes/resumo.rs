//! O que um pedido de agente mudou, em português simples: "criou 3 linhas na camada EIXO",
//! "apagou 1 polilinha", "alterou 2 objetos", "abriu planta.dxf".

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use cadcraft_doc::{Drawing, Entity, Handle};
use serde_json::Value;

use crate::control::ControlRequest;

/// Quantos objetos o realce e o "mostrar" de uma ação guardam.
const OBJETOS_GUARDADOS: usize = 2_000;

/// A diferença entre o desenho antes e depois de um pedido.
#[derive(Default)]
pub struct Diferenca {
    /// Os criados: o tipo (nome do Propriedades) e a camada.
    pub criados: Vec<(Handle, &'static str, String)>,
    /// Os apagados, pelo tipo.
    pub apagados: Vec<&'static str>,
    pub alterados: Vec<Handle>,
    /// As camadas novas.
    pub camadas: Vec<String>,
    /// O desenho mudou em outra coisa (estilos, ajustes, blocos…).
    pub outras: bool,
}

impl Diferenca {
    pub fn vazia(&self) -> bool {
        self.criados.is_empty() && self.apagados.is_empty() && self.alterados.is_empty() && self.camadas.is_empty() && !self.outras
    }

    /// Os objetos a realçar: os criados e os alterados.
    pub fn objetos(&self) -> Vec<Handle> {
        self.criados.iter().map(|(h, _, _)| *h).chain(self.alterados.iter().copied()).take(OBJETOS_GUARDADOS).collect()
    }
}

/// Todos os objetos do desenho (modelo e layouts), pelo handle.
fn objetos(d: &Drawing) -> HashMap<Handle, &Arc<Entity>> {
    d.model.iter().chain(d.layouts.iter().flat_map(|l| l.entities.iter())).map(|e| (e.handle, e)).collect()
}

/// O que mudou de `antes` para `depois` (o mesmo desenho, antes e depois de um pedido).
pub fn diferenca(antes: &Arc<Drawing>, depois: &Arc<Drawing>) -> Diferenca {
    if Arc::ptr_eq(antes, depois) {
        return Diferenca::default();
    }
    let (a, d) = (objetos(antes), objetos(depois));
    let mut dif = Diferenca::default();
    for (h, e) in &d {
        match a.get(h) {
            None => dif.criados.push((*h, e.kind.type_name(), e.common.layer.clone())),
            Some(velho) if !Arc::ptr_eq(velho, e) && velho != e => dif.alterados.push(*h),
            Some(_) => {}
        }
    }
    for (h, e) in &a {
        if !d.contains_key(h) {
            dif.apagados.push(e.kind.type_name());
        }
    }
    dif.criados.sort_by_key(|(h, _, _)| *h);
    dif.alterados.sort();
    dif.camadas = depois.layers.iter().filter(|c| antes.layer(&c.name).is_none()).map(|c| c.name.clone()).collect();
    dif.outras = dif.criados.is_empty() && dif.apagados.is_empty() && dif.alterados.is_empty() && dif.camadas.is_empty();
    dif
}

/// O nome em português de um tipo de objeto, no singular ou no plural.
fn nome(tipo: &str, n: usize) -> &'static str {
    let (um, varios) = match tipo {
        "Line" => ("linha", "linhas"),
        "Circle" => ("círculo", "círculos"),
        "Arc" => ("arco", "arcos"),
        "Polyline" | "3D Polyline" => ("polilinha", "polilinhas"),
        "Text" | "MText" => ("texto", "textos"),
        "Hatch" => ("hachura", "hachuras"),
        "Dimension" => ("cota", "cotas"),
        "Block Reference" => ("bloco", "blocos"),
        "Point" => ("ponto", "pontos"),
        "Ellipse" => ("elipse", "elipses"),
        "Spline" => ("spline", "splines"),
        "Leader" | "Multileader" => ("chamada", "chamadas"),
        "Table" => ("tabela", "tabelas"),
        "Raster Image" => ("imagem", "imagens"),
        "Viewport" => ("janela de layout", "janelas de layout"),
        "Ray" | "Xline" => ("linha de construção", "linhas de construção"),
        "Region" => ("região", "regiões"),
        "2D Solid" => ("sólido 2D", "sólidos 2D"),
        _ => ("objeto", "objetos"),
    };
    if n == 1 { um } else { varios }
}

/// "criou 3 linhas na camada EIXO; criou 1 círculo na camada 0; apagou 1 polilinha; alterou 2 objetos".
pub fn frase(dif: &Diferenca) -> String {
    let mut partes = Vec::new();
    for camada in dif.camadas.iter().take(3) {
        partes.push(format!("criou a camada {camada}"));
    }
    let mut grupos: BTreeMap<(&str, &str), usize> = BTreeMap::new();
    for (_, tipo, camada) in &dif.criados {
        *grupos.entry((tipo, camada.as_str())).or_default() += 1;
    }
    let total = grupos.len();
    for ((tipo, camada), n) in grupos.into_iter().take(3) {
        partes.push(format!("criou {n} {} na camada {camada}", nome(tipo, n)));
    }
    if total > 3 {
        partes.push(format!("e criou objetos em mais {} camadas ou tipos", total - 3));
    }
    let mut apagados: BTreeMap<&str, usize> = BTreeMap::new();
    for tipo in &dif.apagados {
        *apagados.entry(tipo).or_default() += 1;
    }
    for (tipo, n) in apagados.into_iter().take(3) {
        partes.push(format!("apagou {n} {}", nome(tipo, n)));
    }
    if !dif.alterados.is_empty() {
        let n = dif.alterados.len();
        partes.push(format!("alterou {n} {}", if n == 1 { "objeto" } else { "objetos" }));
    }
    if dif.outras {
        partes.push("mudou os ajustes do desenho".to_string());
    }
    partes.join("; ")
}

/// O nome do arquivo de um caminho.
fn arquivo(caminho: &str) -> &str {
    caminho.rsplit(['/', '\\']).next().unwrap_or(caminho)
}

/// Um texto numa linha, cortado em `max` caracteres.
fn curto(texto: &str, max: usize) -> String {
    let linha = texto.lines().find(|l| !l.trim().is_empty()).unwrap_or("").trim();
    if linha.chars().count() > max { format!("{}…", linha.chars().take(max).collect::<String>()) } else { linha.to_string() }
}

/// O rótulo do pedido no histórico: o comando ou a ferramenta, como o agente mandou.
pub fn rotulo(req: &ControlRequest) -> String {
    let p = &req.params;
    let s = |k: &str| p.get(k).and_then(Value::as_str);
    match req.method.as_str() {
        "cmdline.input" => match curto(s("text").unwrap_or(""), 60) {
            t if t.is_empty() => "Enter".to_string(),
            t => t,
        },
        "cmdline.script" => format!("script ({} linhas)", s("text").unwrap_or("").lines().count()),
        "cmdline.key" => format!("tecla {}", s("key").unwrap_or("enter")),
        "engine.execute" | "command" => match s("command").or(s("id")).unwrap_or("?") {
            "new" => "novo desenho".to_string(),
            "open" => format!("abrir {}", p.get("params").and_then(|q| q.get("path")).and_then(Value::as_str).map_or("arquivo", arquivo)),
            "entities" => "consultar objetos".to_string(),
            "texts" => "procurar textos".to_string(),
            id => id.to_string(),
        },
        "app.open" => format!("abrir {}", s("path").map_or("arquivo", arquivo)),
        "app.save" => s("path").map_or_else(|| "salvar".to_string(), |c| format!("salvar como {}", arquivo(c))),
        "drawing.inspect" | "document.inspect" => "consultar o desenho".to_string(),
        "ui.render" => "ver o desenho (imagem)".to_string(),
        "ui.pointer" => "clicar no desenho".to_string(),
        "ui.menu.invoke" => format!("menu {}", s("command").unwrap_or("?")),
        outro => outro.to_string(),
    }
}

/// O pedido só lê (não muda o desenho mesmo quando dá certo).
fn so_le(req: &ControlRequest) -> bool {
    let cmd = req.params.get("command").and_then(Value::as_str).unwrap_or("");
    matches!(req.method.as_str(), "drawing.inspect" | "document.inspect" | "ui.render" | "cmdline.state")
        || (matches!(req.method.as_str(), "engine.execute" | "command") && matches!(cmd, "entities" | "texts" | "drawing.inspect" | "document.bytes"))
}

/// O pedido só mexe na vista (zoom, pan).
fn so_vista(req: &ControlRequest) -> bool {
    let vista =
        |c: &str| matches!(c.trim_start_matches('\'').to_ascii_lowercase().as_str(), "zoom" | "z" | "pan" | "p" | "view" | "-view" | "regen" | "re");
    match req.method.as_str() {
        "engine.execute" | "command" => req.params.get("command").and_then(Value::as_str).is_some_and(vista),
        "cmdline.input" => req.params.get("text").and_then(Value::as_str).and_then(|t| t.split_whitespace().next()).is_some_and(vista),
        _ => false,
    }
}

/// O resumo de um pedido: o erro, os desenhos abertos ou criados, o que mudou no desenho.
pub fn resumo(req: &ControlRequest, resposta: &Value, dif: Option<&Diferenca>, novos: &[String], fechados: usize) -> (String, bool) {
    if resposta.get("ok").and_then(Value::as_bool) == Some(false) {
        let e = resposta.get("error").and_then(Value::as_str).unwrap_or("erro");
        return (format!("erro: {}", curto(e, 140)), true);
    }
    // Uma linha que a linha de comando recusou volta `ok` com `error`.
    if let Some(e) = resposta.get("result").and_then(|r| r.get("error")).and_then(Value::as_str) {
        return (format!("recusado: {}", curto(e, 140)), true);
    }
    let mut partes = Vec::new();
    for titulo in novos {
        let criado = matches!(req.params.get("command").and_then(Value::as_str), Some("new"));
        partes.push(if criado { format!("criou o desenho {titulo}") } else { format!("abriu {titulo}") });
    }
    if fechados > 0 {
        partes.push(format!("fechou {fechados} {}", if fechados == 1 { "desenho" } else { "desenhos" }));
    }
    if let Some(dif) = dif.filter(|d| !d.vazia()) {
        partes.push(frase(dif));
    }
    let cmd = req.params.get("command").and_then(Value::as_str).unwrap_or("");
    if req.method == "app.save" || matches!(cmd, "qsave" | "save" | "saveas") {
        partes.push("salvou o desenho".to_string());
    }
    if partes.is_empty() {
        partes.push(if so_le(req) {
            "consultou, sem mudar nada".to_string()
        } else if so_vista(req) {
            "mudou a vista".to_string()
        } else {
            "nada mudou no desenho".to_string()
        });
    }
    (partes.join("; "), false)
}
