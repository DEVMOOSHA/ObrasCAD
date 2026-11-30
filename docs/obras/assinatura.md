# Assinatura digital do Obras CAD

O build do GitHub (`.github/workflows/obras-build.yml`) já sabe assinar o Windows e o Mac. Ele
assina sozinho assim que os segredos abaixo forem cadastrados no repositório. Sem eles, gera tudo
sem assinatura, como hoje, e não falha.

O Linux (AppImage) e a versão do navegador (o Obras serve em `/cad/`) não precisam de assinatura.

## Por que assinar

Sem assinatura, quem baixa vê avisos na primeira vez:

- **Windows**: "O Windows protegeu o computador" (SmartScreen), com "Editor desconhecido". A pessoa
  precisa clicar em **Mais informações** e **Executar assim mesmo**.
- **Mac**: "não é possível verificar o desenvolvedor". A pessoa precisa usar **botão direito > Abrir**
  ou ir em **Ajustes do Sistema > Privacidade e Segurança > Abrir Mesmo Assim**.

As notas de cada versão no GitHub só mostram essas instruções quando aquele build saiu sem
assinatura. Com os segredos cadastrados, o texto some sozinho.

## O que comprar

### Mac: Apple Developer Program

- Inscrição em <https://developer.apple.com/programs/enroll/>: **US$ 99 por ano**.
- Pode ser como pessoa física ou como empresa. Como empresa, a Apple pede o número D-U-N-S (gratuito,
  pedido pelo próprio site da Apple) e o nome que aparece para o usuário é o da empresa.
- Depois de aprovado, quem é o dono da conta ("Account Holder") cria o certificado
  **Developer ID Application**: no Xcode, em **Settings > Accounts > Manage Certificates > + >
  Developer ID Application**, ou no site, em **Certificates, IDs & Profiles**.

### Windows: escolha uma das duas

1. **Azure Trusted Signing** (recomendado): serviço da Microsoft, cerca de **US$ 10 por mês** no plano
   Basic, pago na assinatura da Azure. A Microsoft confere os documentos da empresa antes de liberar.
   Confira no cadastro se a empresa pode ser validada: no lançamento a Microsoft só aceitava
   empresas de alguns países (Estados Unidos, Canadá, União Europeia e Reino Unido). Se o Brasil não
   estiver na lista, use a opção 2.
2. **Certificado de assinatura de código** ("code signing") comprado de uma autoridade certificadora
   (Sectigo, DigiCert, Certum, SSL.com e outras). O preço varia: compare antes. O workflow usa o
   certificado em arquivo **.pfx**. Atenção: desde 2023 quase todas as autoridades entregam esse
   certificado num token USB ou na nuvem delas, e não mais como arquivo. Nesse caso o arquivo
   `packaging/windows/sign.ps1` (o único lugar a mudar) precisa ser ajustado para a ferramenta da
   autoridade. Pergunte antes de comprar se ela oferece assinatura em nuvem que funcione no GitHub
   Actions.

Com qualquer uma das duas, o nome da empresa aparece em **Editor**, no lugar de "Editor
desconhecido". O SmartScreen ainda pode aparecer nas primeiras semanas de um certificado novo: ele
some à medida que mais pessoas baixam e instalam o programa (a Microsoft chama isso de reputação).

## Onde colocar os segredos

No GitHub: **DEVMOOSHA/ObrasCAD > Settings > Secrets and variables > Actions > New repository
secret**. Um segredo por linha da tabela, com o nome exatamente como está. O GitHub não mostra o
valor depois de salvo, e o workflow só entrega os segredos aos passos que assinam (a compilação
nunca os recebe).

### Mac (os cinco)

| Segredo | O que colar |
| --- | --- |
| `APPLE_CERTIFICATE` | O certificado Developer ID exportado em .p12, convertido em texto base64 (abaixo). |
| `APPLE_CERTIFICATE_PASSWORD` | A senha que você escolheu ao exportar o .p12. |
| `APPLE_ID` | O e-mail da conta Apple do programa de desenvolvedor. |
| `APPLE_PASSWORD` | Uma **senha de app** (não a senha da conta): em <https://account.apple.com>, **Início de sessão e segurança > Senhas de app**. |
| `APPLE_TEAM_ID` | O código de 10 letras e números do time, em <https://developer.apple.com/account>, **Membership details**. |

Para gerar o .p12: no Mac, abra **Acesso às Chaves**, em **Meus Certificados** clique com o botão
direito em "Developer ID Application: …", **Exportar**, formato .p12, com uma senha. Para converter
em texto e copiar:

```sh
base64 -i Certificados.p12 | pbcopy
```

Só com `APPLE_CERTIFICATE` e a senha, o app sai assinado mas sem notarização (o Mac ainda avisa).
Com os cinco, o build assina, envia para a Apple conferir (notarização, alguns minutos), grampeia o
resultado no app e no DMG ("staple") e o Mac abre sem aviso, mesmo sem internet.

### Windows, opção 1: Azure Trusted Signing (os seis)

| Segredo | O que colar |
| --- | --- |
| `AZURE_TENANT_ID` | O ID do diretório (locatário) da Azure. |
| `AZURE_CLIENT_ID` | O ID do aplicativo registrado para o GitHub (**Microsoft Entra ID > Registros de aplicativo**). |
| `AZURE_CLIENT_SECRET` | Um segredo do cliente desse aplicativo (**Certificados e segredos**). |
| `AZURE_SIGNING_ENDPOINT` | O endereço da região da conta de assinatura, por exemplo `https://eus.codesigning.azure.net`. |
| `AZURE_SIGNING_ACCOUNT` | O nome da conta de assinatura (Trusted Signing account). |
| `AZURE_CERT_PROFILE` | O nome do perfil de certificado criado nessa conta. |

O aplicativo registrado precisa da função **Trusted Signing Certificate Profile Signer** na conta de
assinatura (**Controle de acesso (IAM) > Adicionar atribuição de função**).

### Windows, opção 2: certificado .pfx (os dois)

| Segredo | O que colar |
| --- | --- |
| `WINDOWS_CERTIFICATE` | O arquivo .pfx convertido em texto base64 (abaixo). |
| `WINDOWS_CERTIFICATE_PASSWORD` | A senha do .pfx. |

No PowerShell do Windows, para converter e copiar:

```powershell
[Convert]::ToBase64String([IO.File]::ReadAllBytes("certificado.pfx")) | Set-Clipboard
```

Se os dois jeitos estiverem cadastrados, vale o .pfx.

## Como conferir que funcionou

Depois de cadastrar, rode o build de novo (**Actions > Obras CAD — build Windows, Mac, Linux e web > Run workflow**, ou o
próximo push na `main`).

- **No log do build**: o passo "Mac – assinar, notarizar e gerar o DMG" mostra `notarização: 1` e
  termina com `source=Notarized Developer ID`. O passo "Windows – assinar e empacotar" mostra o
  `signtool` assinando `ObrasCAD.exe` e `ObrasCAD-Windows.msi`, sem o aviso "unsigned".
- **Nas notas da versão**: o texto do SmartScreen e o do "Abrir" do Mac não aparecem mais.
- **No Windows**: botão direito no `ObrasCAD-Windows.msi` > **Propriedades > Assinaturas Digitais**
  mostra o nome da empresa.
- **No Mac**: depois de instalar, no Terminal,
  `spctl -a -vv "/Applications/Obras CAD.app"` responde `accepted` e `source=Notarized Developer ID`.

## O que muda para quem usa

- **Windows**: o instalador e o programa mostram o nome da empresa. O SmartScreen some com o tempo
  (veja a reputação acima). Quem já tem o Obras CAD instalado só instala a versão nova por cima.
- **Mac**: o app abre com dois cliques, sem passar por Privacidade e Segurança. Na primeira abertura
  da primeira versão assinada, o Mac pode pedir a senha do computador para liberar ao app a conta do
  Obras guardada no Acesso às Chaves (clique em **Sempre Permitir**), ou pedir para entrar de novo
  no Obras. Isso acontece uma vez só.
- **Linux e navegador**: nada muda.

## Renovação

- Apple: a inscrição é anual. O certificado Developer ID vale 5 anos; quando trocar, exporte o novo
  .p12 e substitua `APPLE_CERTIFICATE` e `APPLE_CERTIFICATE_PASSWORD`. Versões já publicadas
  continuam abrindo.
- Azure Trusted Signing: a Microsoft renova os certificados sozinha; basta manter a assinatura da
  Azure paga e o segredo do cliente (`AZURE_CLIENT_SECRET`) dentro da validade que você escolheu.
- Certificado .pfx: troque `WINDOWS_CERTIFICATE` e a senha quando renovar.
