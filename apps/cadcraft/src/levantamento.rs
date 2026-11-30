//! Obras CAD: as medidas do desenho por camada, para o levantamento da obra no Obras.
//!
//! É o mesmo cálculo do Obras CAD do navegador (`apps/web/lib/cad/levantamento-cad.ts` no Obras, `lerResultadoCad`),
//! passado para Rust para o número do programa sair igual ao do navegador. O motor dá três relatórios do desenho
//! aberto, os mesmos que o navegador pede pela API da página:
//!
//! * `usage {type: "layers"}`: quantos objetos cada camada tem (no modelo e nas folhas);
//! * `shapes`, paginado: cada forma FECHADA (polilinha fechada, círculo, elipse, spline fechada) com a camada, a área e o
//!   perímetro, em unidades do desenho;
//! * `entities` de Line, Polyline, Arc, Ellipse e Spline, paginado: a geometria das linhas ABERTAS, de que o comprimento
//!   sai aqui (o motor não o devolve pronto).
//!
//! Os três viram uma linha por camada ([`MedidaDaCamada`]); o Obras converte para metros pela unidade do desenho.

use std::collections::{HashMap, HashSet};
use std::f64::consts::PI;

use serde_json::{Value, json};

/// O que o desenho mediu numa camada, em unidades do desenho.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MedidaDaCamada {
    pub camada: String,
    /// Objetos na camada, no modelo e nas folhas (`usage`).
    pub objetos: u64,
    /// Formas fechadas medidas (`shapes`).
    pub formas: u64,
    /// Soma das áreas das formas fechadas.
    pub area: f64,
    /// Soma dos perímetros das formas fechadas.
    pub perimetro: f64,
    /// Linhas abertas medidas (linha, polilinha aberta, arco, arco de elipse, spline aberta).
    pub linhas: u64,
    /// Soma dos comprimentos das linhas abertas.
    pub comprimento: f64,
}

impl MedidaDaCamada {
    /// Como o `levantamento_cad_enviar` do Obras recebe a medida.
    pub fn json(&self) -> Value {
        json!({
            "camada": self.camada,
            "objetos": self.objetos,
            "formas": self.formas,
            "area": self.area,
            "perimetro": self.perimetro,
            "linhas": self.linhas,
            "comprimento": self.comprimento,
        })
    }
}

/// Os tipos que se pedem ao `entities` para medir as linhas abertas ("Polyline" traz a 2D e a 3D).
pub const TIPOS_DE_LINHA: [&str; 5] = ["Line", "Polyline", "Arc", "Ellipse", "Spline"];

/// A unidade do desenho: quanto vale uma unidade do desenho em metros.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnidadeDoDesenho {
    M,
    Cm,
    Mm,
}

impl UnidadeDoDesenho {
    pub const TODAS: [UnidadeDoDesenho; 3] = [UnidadeDoDesenho::M, UnidadeDoDesenho::Cm, UnidadeDoDesenho::Mm];

    /// Pelo código INSUNITS do cabeçalho (4 mm, 5 cm, 6 m); sem ele, metro.
    pub fn do_insunits(codigo: Option<i64>) -> UnidadeDoDesenho {
        match codigo {
            Some(4) => UnidadeDoDesenho::Mm,
            Some(5) => UnidadeDoDesenho::Cm,
            _ => UnidadeDoDesenho::M,
        }
    }

    /// Como o Obras a recebe: "m", "cm" ou "mm".
    pub fn codigo(self) -> &'static str {
        match self {
            UnidadeDoDesenho::M => "m",
            UnidadeDoDesenho::Cm => "cm",
            UnidadeDoDesenho::Mm => "mm",
        }
    }

    pub fn metros(self) -> f64 {
        match self {
            UnidadeDoDesenho::M => 1.0,
            UnidadeDoDesenho::Cm => 0.01,
            UnidadeDoDesenho::Mm => 0.001,
        }
    }
}

/// A unidade do serviço no levantamento.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnidadeDoServico {
    /// Soma das áreas das formas fechadas.
    M2,
    /// Soma dos comprimentos das linhas abertas e dos perímetros das formas fechadas.
    M,
    /// Contagem de objetos.
    Un,
}

impl UnidadeDoServico {
    pub const TODAS: [UnidadeDoServico; 3] = [UnidadeDoServico::M2, UnidadeDoServico::M, UnidadeDoServico::Un];

    pub fn codigo(self) -> &'static str {
        match self {
            UnidadeDoServico::M2 => "m²",
            UnidadeDoServico::M => "m",
            UnidadeDoServico::Un => "un",
        }
    }

    pub fn do_codigo(codigo: &str) -> Option<UnidadeDoServico> {
        UnidadeDoServico::TODAS.into_iter().find(|u| u.codigo() == codigo.trim())
    }

    /// A sugestão para uma camada: m² quando há área, m quando há linha, un no resto (como o navegador).
    pub fn sugerida(m: &MedidaDaCamada) -> UnidadeDoServico {
        if m.area > 0.0 {
            UnidadeDoServico::M2
        } else if m.comprimento > 0.0 {
            UnidadeDoServico::M
        } else {
            UnidadeDoServico::Un
        }
    }
}

/// A medida de uma camada na unidade do serviço, já em metros (o que o Obras vai gravar).
pub fn quantidade_da_camada(m: &MedidaDaCamada, unidade: UnidadeDoServico, desenho: UnidadeDoDesenho) -> f64 {
    let metros = desenho.metros();
    match unidade {
        UnidadeDoServico::M2 => m.area * metros * metros,
        UnidadeDoServico::M => (m.perimetro + m.comprimento) * metros,
        UnidadeDoServico::Un => m.objetos as f64,
    }
}

// ── Comprimento das linhas abertas, pela geometria do `entities` ─────────────────────────────────────────────────

const DOIS_PI: f64 = 2.0 * PI;

#[derive(Clone, Copy, Debug)]
struct Ponto {
    x: f64,
    y: f64,
    z: f64,
}

fn numero(v: &Value) -> f64 {
    v.as_f64().filter(|n| n.is_finite()).unwrap_or(0.0)
}

fn lista(v: &Value) -> impl Iterator<Item = &serde_json::Map<String, Value>> {
    v.as_array().into_iter().flatten().filter_map(Value::as_object)
}

fn ponto(v: &Value) -> Option<Ponto> {
    let (x, y) = (v.get("x")?.as_f64()?, v.get("y")?.as_f64()?);
    (x.is_finite() && y.is_finite()).then(|| Ponto { x, y, z: v.get("z").map_or(0.0, numero) })
}

fn distancia(a: Ponto, b: Ponto) -> f64 {
    ((b.x - a.x).powi(2) + (b.y - a.y).powi(2) + (b.z - a.z).powi(2)).sqrt()
}

/// O ângulo varrido de `inicio` a `fim` no sentido anti-horário, em (0, 2π].
fn varredura(inicio: f64, fim: f64) -> f64 {
    let v = (fim - inicio) % DOIS_PI;
    if v <= 1e-12 { v + DOIS_PI } else { v }
}

/// Um trecho de polilinha: reto, ou arco quando tem `bulge` (a tangente de um quarto do ângulo do arco).
/// Arco = corda · θ / (2 · sen(θ/2)).
fn trecho(a: Ponto, b: Ponto, bulge: f64) -> f64 {
    let corda = distancia(a, b);
    if bulge.abs() < 1e-12 || corda == 0.0 {
        return corda;
    }
    let teta = 4.0 * bulge.abs().atan();
    corda * teta / (2.0 * (teta / 2.0).sin())
}

/// Os vértices de uma polilinha (a LWPOLYLINE traz `vertices[].p` e `bulge`; a 2D/3D, `points` ou `vertices`).
fn vertices_da_polilinha(g: &Value) -> Vec<(Ponto, f64)> {
    let brutos = g.get("vertices").filter(|v| v.is_array()).or_else(|| g.get("points").filter(|v| v.is_array()));
    brutos
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|v| {
            let p = v.get("p").or_else(|| v.get("point")).unwrap_or(v);
            Some((ponto(p)?, v.get("bulge").map_or(0.0, numero)))
        })
        .collect()
}

/// Comprimento de um arco de elipse (sem fórmula fechada): Simpson sobre √(a²·sen²t + b²·cos²t).
fn comprimento_da_elipse(a: f64, b: f64, inicio: f64, fim: f64) -> f64 {
    let v = varredura(inicio, fim);
    let n = (2.0 * (v / DOIS_PI * 256.0).ceil()).max(16.0) as usize;
    let h = v / n as f64;
    let f = |t: f64| (a * a * t.sin().powi(2) + b * b * t.cos().powi(2)).sqrt();
    let mut soma = f(inicio) + f(inicio + v);
    for i in 1..n {
        soma += if i % 2 == 1 { 4.0 } else { 2.0 } * f(inicio + i as f64 * h);
    }
    soma * h / 3.0
}

/// Comprimento de uma spline (B-spline, racional quando tem pesos): pontos pelo algoritmo de de Boor, 64 por intervalo
/// de nós, e a soma das cordas. Com os nós inválidos, a linha pelos pontos de ajuste; sem eles, não mede.
fn comprimento_da_spline(g: &Value) -> Option<f64> {
    let controle: Vec<Option<Ponto>> = g.get("control").and_then(Value::as_array).into_iter().flatten().map(ponto).collect();
    let grau = g.get("degree").map_or(0.0, numero);
    let nos: Vec<f64> = g.get("knots").and_then(Value::as_array).into_iter().flatten().map(numero).collect();
    let n = controle.len();
    let valida = grau >= 1.0 && (n as f64) > grau && nos.len() as f64 == n as f64 + grau + 1.0 && controle.iter().all(Option::is_some);
    if !valida {
        let ajuste: Vec<Ponto> = g.get("fit").and_then(Value::as_array).into_iter().flatten().filter_map(ponto).collect();
        if ajuste.len() < 2 {
            return None;
        }
        return Some(ajuste.windows(2).map(|w| distancia(w[0], w[1])).sum());
    }
    let grau = grau as usize;
    let pontos: Vec<Ponto> = controle.into_iter().flatten().collect();
    let brutos: Vec<f64> = g.get("weights").and_then(Value::as_array).into_iter().flatten().map(numero).collect();
    let pesos = if brutos.len() == n && brutos.iter().all(|w| *w > 0.0) { brutos } else { vec![1.0; n] };

    let em = |t: f64, k: usize| -> Ponto {
        let mut d: Vec<[f64; 4]> = (0..=grau)
            .map(|j| {
                let i = j + k - grau;
                let w = pesos[i];
                [pontos[i].x * w, pontos[i].y * w, pontos[i].z * w, w]
            })
            .collect();
        for r in 1..=grau {
            for j in (r..=grau).rev() {
                let esq = nos[j + k - grau];
                let den = nos[j + 1 + k - r] - esq;
                let alfa = if den == 0.0 { 0.0 } else { (t - esq) / den };
                let (anterior, atual) = (d[j - 1], d[j]);
                d[j] = std::array::from_fn(|eixo| (1.0 - alfa) * anterior[eixo] + alfa * atual[eixo]);
            }
        }
        let [x, y, z, w] = d[grau];
        Ponto { x: x / w, y: y / w, z: z / w }
    };

    let mut total = 0.0;
    for k in grau..n {
        let (u0, u1) = (nos[k], nos[k + 1]);
        if u1 <= u0 {
            continue;
        }
        let mut anterior = em(u0, k);
        for s in 1..=64 {
            let atual = em(u0 + (u1 - u0) * s as f64 / 64.0, k);
            total += distancia(anterior, atual);
            anterior = atual;
        }
    }
    Some(total)
}

/// O comprimento de uma linha ABERTA pela geometria que o `entities` devolve, em unidades do desenho. `None` para o
/// que é fechado (já medido pelo `shapes`, no perímetro) ou não é linha.
pub fn comprimento_da_geometria(g: &Value) -> Option<f64> {
    let fechado = g.get("closed").and_then(Value::as_bool) == Some(true);
    match g.get("type").and_then(Value::as_str)? {
        "line" => Some(distancia(ponto(g.get("a")?)?, ponto(g.get("b")?)?)),
        "arc" => {
            let r = g.get("radius").map_or(0.0, numero);
            (r > 0.0).then(|| r * varredura(g.get("start").map_or(0.0, numero), g.get("end").map_or(0.0, numero)))
        }
        "ellipse" => {
            let eixo = ponto(g.get("major")?)?;
            let a = (eixo.x * eixo.x + eixo.y * eixo.y + eixo.z * eixo.z).sqrt();
            let b = a * g.get("ratio").map_or(0.0, numero);
            let (inicio, fim) = (g.get("start").map_or(0.0, numero), g.get("end").map_or(0.0, numero));
            // A elipse inteira é forma fechada.
            if a <= 0.0 || b <= 0.0 || varredura(inicio, fim) >= DOIS_PI - 1e-9 {
                return None;
            }
            Some(comprimento_da_elipse(a, b, inicio, fim))
        }
        "spline" if !fechado => comprimento_da_spline(g),
        "lwPolyline" | "polyline" | "polyline2d" | "polyline3d" if !fechado => {
            let v = vertices_da_polilinha(g);
            (v.len() >= 2).then(|| v.windows(2).map(|w| trecho(w[0].0, w[1].0, w[0].1)).sum())
        }
        _ => None,
    }
}

/// A linha de `nome` (sem distinguir maiúsculas), criada na primeira vez; `ordem` guarda a ordem de chegada.
fn linha<'a>(ordem: &mut Vec<String>, por_nome: &'a mut HashMap<String, MedidaDaCamada>, nome: &str) -> &'a mut MedidaDaCamada {
    let chave = nome.to_lowercase();
    if !por_nome.contains_key(&chave) {
        ordem.push(chave.clone());
    }
    por_nome.entry(chave).or_insert_with(|| MedidaDaCamada { camada: nome.to_string(), ..Default::default() })
}

/// Junta o `usage` (camadas), as páginas do `shapes` (formas fechadas) e as do `entities` (linhas abertas) numa linha por
/// camada. O que o `shapes` já mediu (pelo handle) não entra de novo como linha. Camada sem objeto nenhum fica de fora;
/// o nome se compara sem distinguir maiúsculas, como no CAD.
pub fn ler_resultado(usage: &Value, paginas_do_shapes: &[Value], paginas_das_linhas: &[Value]) -> Vec<MedidaDaCamada> {
    let mut ordem: Vec<String> = Vec::new();
    let mut por_nome: HashMap<String, MedidaDaCamada> = HashMap::new();
    for item in lista(usage.get("items").unwrap_or(&Value::Null)) {
        if item.get("type").and_then(Value::as_str) != Some("layer") {
            continue;
        }
        let Some(nome) = item.get("name").and_then(Value::as_str) else { continue };
        linha(&mut ordem, &mut por_nome, nome).objetos += item.get("entities").map_or(0.0, numero) as u64;
    }
    let mut ja_medidos: HashSet<String> = HashSet::new();
    for pagina in paginas_do_shapes {
        for forma in lista(pagina.get("shapes").unwrap_or(&Value::Null)) {
            let Some(camada) = forma.get("layer").and_then(Value::as_str) else { continue };
            if let Some(handle) = forma.get("handle").and_then(Value::as_str) {
                ja_medidos.insert(handle.to_string());
            }
            let m = linha(&mut ordem, &mut por_nome, camada);
            m.formas += 1;
            m.area += forma.get("area").map_or(0.0, numero).abs();
            m.perimetro += forma.get("perimeter").map_or(0.0, numero);
        }
    }
    for pagina in paginas_das_linhas {
        for entidade in lista(pagina.get("entities").unwrap_or(&Value::Null)) {
            let Some(camada) = entidade.get("layer").and_then(Value::as_str) else { continue };
            // Uma polilinha pode vir em duas consultas, e a fechada já está no `shapes`.
            if let Some(handle) = entidade.get("handle").and_then(Value::as_str)
                && !ja_medidos.insert(handle.to_string())
            {
                continue;
            }
            let Some(comprimento) = entidade.get("geometry").and_then(comprimento_da_geometria).filter(|c| c.is_finite()) else { continue };
            let m = linha(&mut ordem, &mut por_nome, camada);
            m.linhas += 1;
            m.comprimento += comprimento;
        }
    }
    let mut medidas: Vec<MedidaDaCamada> =
        ordem.into_iter().filter_map(|k| por_nome.remove(&k)).filter(|m| m.objetos > 0 || m.formas > 0 || m.linhas > 0).collect();
    medidas.sort_by(|a, b| {
        b.area
            .total_cmp(&a.area)
            .then((b.perimetro + b.comprimento).total_cmp(&(a.perimetro + a.comprimento)))
            .then(b.objetos.cmp(&a.objetos))
            .then(a.camada.to_lowercase().cmp(&b.camada.to_lowercase()))
    });
    medidas
}

/// Um número inteiro do JSON (offset, contagem); o motor recusa `0.0` onde espera `0`.
fn inteiro(v: Option<&Value>) -> u64 {
    v.map_or(0.0, numero).max(0.0) as u64
}

/// Se o `shapes` tem mais páginas: o próximo `offset`.
fn proxima_pagina_do_shapes(pagina: &Value) -> Option<u64> {
    (pagina.get("truncated").and_then(Value::as_bool) == Some(true)).then(|| inteiro(pagina.get("offset")) + inteiro(pagina.get("returned")))
}

/// Se o `entities` tem mais páginas (`count` além do que veio): o próximo `offset`.
fn proxima_pagina_das_entidades(pagina: &Value) -> Option<u64> {
    let devolvidas = inteiro(pagina.get("returned"));
    let proximo = inteiro(pagina.get("offset")) + devolvidas;
    (devolvidas > 0 && proximo < inteiro(pagina.get("count"))).then_some(proximo)
}

/// Mede o desenho ativo de `sessao` como o navegador mede: os mesmos comandos do motor, as mesmas páginas.
pub fn medir(sessao: &mut cadcraft_engine::Session) -> Result<Vec<MedidaDaCamada>, String> {
    let mut executar = |comando: &str, params: Value| sessao.execute(comando, &params).map_err(|e| e.to_string());
    let usage = executar("usage", json!({ "type": "layers", "limit": 5000 }))?;
    let mut formas = Vec::new();
    let mut offset = Some(0);
    for _ in 0..100 {
        let Some(o) = offset else { break };
        let pagina = executar("shapes", json!({ "limit": 2000, "offset": o }))?;
        offset = proxima_pagina_do_shapes(&pagina);
        formas.push(pagina);
    }
    let mut linhas = Vec::new();
    for tipo in TIPOS_DE_LINHA {
        let mut offset = Some(0);
        for _ in 0..200 {
            let Some(o) = offset else { break };
            let pagina = executar("entities", json!({ "type": tipo, "limit": 2000, "offset": o }))?;
            offset = proxima_pagina_das_entidades(&pagina);
            linhas.push(pagina);
        }
    }
    Ok(ler_resultado(&usage, &formas, &linhas))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn perto(a: f64, b: f64) -> bool {
        (a - b).abs() <= 1e-6 * b.abs().max(1.0)
    }

    /// As linhas abertas medem pela geometria: reta, arco de polilinha (bulge), arco, arco de elipse e spline.
    #[test]
    fn comprimentos_das_linhas_abertas() {
        let reta = json!({ "type": "line", "a": { "x": 0, "y": 0 }, "b": { "x": 3, "y": 4 } });
        assert!(perto(comprimento_da_geometria(&reta).unwrap_or_default(), 5.0));
        // Meia volta de raio 1 por bulge 1 (de (0,0) a (2,0)): π.
        let meia =
            json!({ "type": "lwPolyline", "closed": false, "vertices": [{ "p": { "x": 0, "y": 0 }, "bulge": 1 }, { "p": { "x": 2, "y": 0 } }] });
        assert!(perto(comprimento_da_geometria(&meia).unwrap_or_default(), PI));
        let arco = json!({ "type": "arc", "radius": 2, "start": 0, "end": PI / 2.0 });
        assert!(perto(comprimento_da_geometria(&arco).unwrap_or_default(), PI));
        // Um quarto de círculo como elipse de razão 1.
        let elipse = json!({ "type": "ellipse", "major": { "x": 1, "y": 0 }, "ratio": 1, "start": 0, "end": PI / 2.0 });
        assert!((comprimento_da_geometria(&elipse).unwrap_or_default() - PI / 2.0).abs() < 1e-9);
        // Um quarto de círculo como spline racional de grau 2.
        let w = std::f64::consts::FRAC_1_SQRT_2;
        let spline = json!({ "type": "spline", "degree": 2, "knots": [0, 0, 0, 1, 1, 1], "weights": [1, w, 1],
            "control": [{ "x": 1, "y": 0 }, { "x": 1, "y": 1 }, { "x": 0, "y": 1 }] });
        assert!((comprimento_da_geometria(&spline).unwrap_or_default() / (PI / 2.0) - 1.0).abs() < 1e-4);
        // O que é fechado fica para o `shapes`.
        assert_eq!(comprimento_da_geometria(&json!({ "type": "lwPolyline", "closed": true, "vertices": [] })), None);
        assert_eq!(
            comprimento_da_geometria(&json!({ "type": "ellipse", "major": { "x": 1, "y": 0 }, "ratio": 0.5, "start": 0, "end": 2.0 * PI })),
            None
        );
    }

    /// Um desenho de verdade, medido pelos comandos do motor: área e perímetro das fechadas, comprimento das abertas e a
    /// contagem por camada, sem medir a mesma polilinha duas vezes.
    #[test]
    fn mede_um_desenho_pelo_motor() {
        let mut s = cadcraft_engine::Session::new();
        let mut run = |id: &str, p: Value| s.execute(id, &p).map(drop).map_err(|e| e.to_string());
        run("layer.new", json!({ "name": "Pavimento", "current": true })).unwrap();
        run("pline", json!({ "vertices": [[0, 0], [10, 0], [10, 4], [0, 4]], "closed": true })).unwrap();
        run("layer.new", json!({ "name": "Meio-fio", "current": true })).unwrap();
        run("pline", json!({ "vertices": [[0, 0], [10, 0], [10, 4]] })).unwrap();
        run("line", json!({ "points": [[0, 10], [3, 14]] })).unwrap();
        let medidas = medir(&mut s).unwrap();
        let camada = |nome: &str| medidas.iter().find(|m| m.camada == nome).cloned().unwrap_or_default();
        let pav = camada("Pavimento");
        assert_eq!((pav.objetos, pav.formas, pav.linhas), (1, 1, 0));
        assert!(perto(pav.area, 40.0) && perto(pav.perimetro, 28.0), "{pav:?}");
        let fio = camada("Meio-fio");
        assert_eq!((fio.objetos, fio.formas, fio.linhas), (2, 0, 2), "{fio:?}");
        assert!(perto(fio.comprimento, 19.0), "{fio:?}");
        // A camada com área vem primeiro.
        assert_eq!(medidas.first().map(|m| m.camada.as_str()), Some("Pavimento"));
        // Em centímetros, 40 unidades² são 0,004 m².
        assert!(perto(quantidade_da_camada(&pav, UnidadeDoServico::M2, UnidadeDoDesenho::Cm), 0.004));
        assert!(perto(quantidade_da_camada(&fio, UnidadeDoServico::M, UnidadeDoDesenho::M), 19.0));
    }
}
