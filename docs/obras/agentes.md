# O Claude (e outros agentes) no Obras CAD

O Obras CAD aceita vários agentes ao mesmo tempo, cada um no seu desenho, e mostra na tela o que
cada um faz. Um agente é um programa ligado ao Obras CAD pelo MCP, como o Claude Code ou o Claude
Desktop.

## Ligar o Claude ao Obras CAD

O Obras CAD precisa estar aberto com a porta de controle (a mesma em todos os agentes, por exemplo
7979). O `--launch` abre o Obras CAD com essa porta quando ele ainda não está aberto (no Mac).

O servidor MCP é o `cadcraft-cli` que vem junto com o Obras CAD:

| Sistema | Executável |
| --- | --- |
| Mac | `/Applications/Obras CAD.app/Contents/MacOS/cadcraft-cli` |
| Windows (instalador) | `C:\Program Files\Obras CAD\cadcraft-cli.exe` |
| Windows (portátil) | `cadcraft-cli.exe`, na pasta do `ObrasCAD.exe` |
| Linux | o próprio `ObrasCAD-Linux.AppImage`, com `cli` antes dos argumentos |

No Claude Code, uma linha só (Mac):

```sh
claude mcp add obras-cad -- "/Applications/Obras CAD.app/Contents/MacOS/cadcraft-cli" mcp --connect 127.0.0.1:7979 --launch
```

No arquivo de configuração do MCP (`.mcp.json` do projeto, ou o do Claude Desktop):

```json
{
  "mcpServers": {
    "obras-cad": {
      "command": "/Applications/Obras CAD.app/Contents/MacOS/cadcraft-cli",
      "args": ["mcp", "--connect", "127.0.0.1:7979", "--launch"]
    }
  }
}
```

No Linux: `"command": "/caminho/ObrasCAD-Linux.AppImage"` e `"args": ["cli", "mcp", "--connect",
"127.0.0.1:7979"]`. No Windows, o caminho do `cadcraft-cli.exe` e os mesmos argumentos, sem o
`--launch` (abra o Obras CAD antes, com `ObrasCAD.exe --control 7979`).

Para abrir o Obras CAD com a porta à mão: `open -a "Obras CAD" --args --control 7979` (Mac),
`ObrasCAD.exe --control 7979` (Windows) ou `ObrasCAD-Linux.AppImage --control 7979` (Linux).

Cada sessão do Claude roda o seu próprio `cadcraft-cli mcp`; podem ser várias ligadas à mesma porta.
O Obras CAD aceita até 16 conexões.

**Um `cadcraft-cli` antigo** (do CADCraft original, por exemplo um 0.20.1 em `~/.local/bin`) ainda
liga, mas não diz quem é: cada conexão aparece como "Conexão N", e o `--launch` procura o app
"CADCraft", não o "Obras CAD". Para ter o nome do Claude no painel e o `--launch` certo, aponte a
configuração para o `cadcraft-cli` do Obras CAD (tabela acima).

## Cada agente no seu desenho

- O desenho de um agente é o que ele abriu (`open`), criou (`new_drawing`) ou escolheu
  (`use_drawing`). Os pedidos dele agem nesse desenho, mesmo que o usuário, ou outro agente, esteja
  com outra aba na frente. A aba do usuário não muda sozinha.
- `open` e `new_drawing` devolvem o desenho (`drawing.id`) e já o deixam como o do agente.
- Sem desenho próprio, o agente age na aba que o usuário tem na frente, como antes.
- Cada agente tem a sua linha de comando: o LINE que um deixou esperando ponto não recebe o texto
  de outro, nem o do usuário.
- Dois agentes no mesmo desenho: os pedidos rodam um por vez, na ordem em que chegam, e cada um vê
  o que o outro já fez.
- O usuário fechou o desenho de um agente: o próximo pedido dele volta com um aviso (e não cai na
  aba da frente). Ele escolhe outro com `use_drawing` ou cria um com `new_drawing`.

### Ferramentas novas do MCP

| Ferramenta | O que faz |
| --- | --- |
| `list_drawings` | Os desenhos abertos: `id`, nome, caminho, de qual obra veio (`obras`), se tem alteração por salvar, quem usa cada um (`usedBy`), qual é o do agente (`yours`) e qual está na frente do usuário (`userTab`). |
| `use_drawing` | `{id, show?}`: o desenho (pelo `id`, nome da aba ou caminho) passa a ser o do agente. `show: true` também o põe na frente do usuário. `id: null` volta a agir na aba da frente. |

As outras ferramentas continuam iguais (`command_line`, `execute`, `inspect_drawing`,
`query_entities`, `render`, `save`…), agora no desenho do agente. No canal de controle, os métodos
são `documents.list` e `documents.use` (veja [control-protocol.md](../control-protocol.md)).

## O painel Agentes

Abre pela barra de status ("N agentes ligados", embaixo, à direita) ou em **Obras ▸ Agentes
ligados…**. Fica junto de Camadas e Propriedades e pode ser movido como eles.

- Uma seção por agente: o nome (o do cliente MCP, com um número: "Claude Code #2"), a cor, o
  desenho em que está e a situação (trabalhando, ocioso, erro, pausado, desligado, saiu).
- O histórico, do mais novo para o mais velho: hora (de Brasília), o comando ou a ferramenta e o
  que mudou em português ("criou 3 linhas na camada EIXO", "apagou 1 polilinha", "salvou o
  desenho"). Erros aparecem em destaque. Clicar numa ação seleciona e enquadra os objetos que ela
  criou ou mudou.
- **Pausar**: os próximos pedidos do agente esperam. Se ficarem mais de 20 segundos esperando,
  voltam para o agente com "pausado pelo usuário" sem rodar. **Continuar** roda os que esperam.
- **Seguir**: a aba do usuário acompanha o desenho em que o agente trabalha. **Parar de seguir**
  devolve o controle.
- **Desligar este agente**: fecha a conexão dele e recusa os próximos pedidos ("desligado pelo
  usuário") até **Religar**.

Fora do painel:

- **Na aba do desenho**: um ponto e uma faixa na cor de cada agente que trabalha ali.
- **No desenho**: o que o agente acabou de criar ou mudar fica contornado na cor dele por alguns
  segundos, com o nome dele perto da última ação.
- **Na linha de comando**: o que o agente manda aparece com o nome dele na frente
  (`[Claude Code #2] Command: LINE`), para não confundir com o que o usuário digitou.

Sem a conta do Obras (programa bloqueado), tudo continua recusado, como antes.

### Pela automação

Tudo que o painel faz também é comando (no `execute` do MCP ou no `engine.execute` do canal de
controle): `ui.agentes` (abre o painel), `ui.agentes.lista` (as sessões e o histórico em JSON),
`ui.agentes.pausar {session, paused?}`, `ui.agentes.seguir {session}` (`session: null` para de
seguir), `ui.agentes.desligar {session, off?}` e `ui.agentes.mostrar {session, action?}`. `session`
é o id da sessão, o nome com o número ("Claude Code #2") ou só o número.

## O que vale saber

- O desfazer (Ctrl+Z) e a seleção são do desenho: num desenho que o usuário e um agente usam
  juntos, o Ctrl+Z do usuário pode desfazer a última ação do agente.
- A ponte MCP manda com cada pedido `session: {id, name}`; o `id` é único por processo do
  `cadcraft-cli`. Fechar e abrir o Claude cria uma sessão nova (outro número).
