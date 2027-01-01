<img src="../logo.png" alt="Logo do AI Quota Bar: dois medidores em níveis diferentes" width="96">

# AI Quota Bar

[English](../README.md) · [Español](README.es.md) · [中文](README.zh.md) · [हिन्दी](README.hi.md) · **Português** · [Français](README.fr.md) · [Русский](README.ru.md) · [Deutsch](README.de.md) · [日本語](README.ja.md)

Widget para Windows que mostra quanto resta dos seus limites do Claude e do Gemini (5 horas e semanal) em uma faixa ao lado do relógio, além dos tokens usados hoje.

Escrito em Rust. Nasceu do widget em C# [`tokens-claude-code`](https://github.com/JordyJ0estar/tokens-claude-code), que é mantido separadamente.

## O que mostra

- **Faixa na barra de tarefas:** uma linha por IA, com o tempo até o reinício de 5 horas e a porcentagem usada dos limites de 5 horas e semanal. Sem permissão para os limites do Claude, mostra os tokens de hoje e da semana.
- **Painel em outro monitor:** o widget flutuante lembra onde você o deixou, inclusive o monitor. Se esse monitor for desconectado, ele vai para a tela principal e volta ao lugar quando reconectado. Em Configurações › Janela é possível mantê-lo visível junto com a faixa.
- **Cartão ao passar o mouse:** mostra também a estimativa de tokens restantes, o horário de reinício, os tokens usados hoje e o contexto da última resposta. Um clique o mantém aberto.
- **Alertas:** uma notificação do Windows quando um limite passa de 80% e outra em 95%, mais uma quando essa cota é renovada. As porcentagens podem ser alteradas em Configurações › Alertas, onde também podem ser desativadas. Outro alerta, uma vez por janela de 5 horas, chega se nesse ritmo a cota acabaria antes de se renovar, com o horário estimado.
- **Avisar as IAs:** desativado por padrão. Ative em Configurações › Integrações para Claude Code, Antigravity ou outro editor (Cursor, Codex, Copilot etc., por um arquivo local) para que a IA que você estiver usando receba os limites restantes e uma recomendação opcional. Uma opção à parte, também desativada e com permissão própria, permite que a IA que coordena repasse tarefas grandes direto ao Claude ou ao Gemini com `claude` ou `agy` sem perguntar toda vez. Desativar, revogar permissões ou desinstalar remove os hooks e o arquivo.
- **Uso:** em Configurações › Uso, os tokens novos de cada IA nos últimos 7 dias, com o cache relido à parte. Se você ativar a permissão “Nomes de projeto e modelo”, também o detalhamento por projeto e por modelo e um custo estimado com preços de API: com uma assinatura você não paga esse valor.
- **Atalhos de teclado:** mostrar ou ocultar o widget, atualizar, abrir Configurações, mostrar na barra de tarefas e fixar sobre outras janelas, de qualquer programa. Vêm vazios e são definidos em Configurações › Atalhos.
- **Idiomas:** a interface está disponível em 9 idiomas (espanhol, inglês, chinês simplificado, hindi, português, francês, russo, alemão e japonês). Segue o idioma do Windows e pode ser alterado em Configurações › Aparência.
- **Modo claro e escuro:** a janela de Configurações segue o modo do Windows, ou você escolhe em Configurações › Aparência. O widget e seu menu usam o tema que você escolher, seja qual for o modo.
- **Configurações:** temas, cores, fonte, tamanho, IAs visíveis, inicialização com o Windows e permissões.

## Instalar

Requer Windows 10 ou 11. Não pede permissões de administrador.

### Com um comando

Abra o PowerShell e cole isto. Ele baixa a versão mais recente, verifica se o arquivo chegou completo e abre o instalador:

```powershell
irm https://raw.githubusercontent.com/JordyJ0estar/ai-quota-bar/main/obtener.ps1 -OutFile "$env:TEMP\obtener.ps1"; powershell -NoProfile -ExecutionPolicy Bypass -File "$env:TEMP\obtener.ps1"
```

### Com seu assistente de IA

Se você usa Claude Code, Antigravity ou outra IA que possa executar comandos, cole isto:

```text
Instale o AI Quota Bar no meu Windows: https://github.com/JordyJ0estar/ai-quota-bar

1. Verifique se estou usando Windows 10 ou 11 de 64 bits.
2. Baixe este script em um arquivo, leia sem executá-lo e me diga em poucas linhas o que ele faz:
   https://raw.githubusercontent.com/JordyJ0estar/ai-quota-bar/main/obtener.ps1
3. Se não houver nada estranho, peça minha permissão e execute esse arquivo (não use “irm | iex”, o Defender bloqueia) em uma janela normal do PowerShell, sem administrador nem sandbox. Se não puder abrir uma, me passe o comando para eu colar.
4. Aguarde: o instalador abre janelas que eu mesmo respondo. Não responda nem aceite permissões por mim.
5. Ao terminar, verifique se %LOCALAPPDATA%\AIQuotaBar\AIQuotaBar.exe existe e se o processo AIQuotaBar está em execução.
6. Se algo falhar, mostre o erro exato. Não desative o antivírus nem outras proteções do Windows.

Não abra nem exiba minhas credenciais do Claude ou do Google: o widget não precisa que você faça isso.
```

### Manualmente

1. Baixe [AIQuotaBar.zip](https://github.com/JordyJ0estar/ai-quota-bar/releases/latest/download/AIQuotaBar.zip), a versão mais recente.
2. Clique com o botão direito no zip › “Extrair Tudo”.
3. Abra `instalar.cmd`, escolha suas opções e clique em “Instalar”.

O programa não é assinado, então o Windows pode mostrar um aviso ao abri-lo: “Mais informações” › “Executar assim mesmo”.

### Atualizar ou remover

Para atualizar, instale novamente por qualquer um dos três caminhos: suas configurações e permissões são mantidas. A versão instalada aparece em Configurações, no canto inferior esquerdo; ao lado, “Buscar atualizações” consulta na hora. Se houver uma mais recente, o Windows avisa uma vez e ali aparece o botão “Atualizar”: ele baixa o zip do GitHub, confere o SHA-256 e abre o instalador, onde você confirma. O widget nunca baixa nem instala nada sem o seu clique. O hash detecta downloads corrompidos, mas vem do mesmo lugar que o zip: não protegeria você se a conta do GitHub fosse invadida.

Para remover: “Desinstalar AI Quota Bar” no menu Iniciar.

## De onde vêm os dados

Cada fonte é ativada com sua própria permissão. Na primeira vez que você abre o programa, uma única janela mostra todas, desativadas, para você decidir uma por uma; depois elas são alteradas em Configurações › Permissões. A permissão de tokens do Claude é obrigatória e só é removida ao revogar todas.

| Dado | Fonte |
|---|---|
| Tokens do Claude | Registros locais do Claude Code. Apenas contadores e datas/horários são lidos. |
| Limites do Claude | `api.anthropic.com`, usando a sessão do Claude Code. O token é usado na memória e não é salvo. |
| Limites do Gemini | `agy usage`, da CLI do Antigravity. |
| Tokens do Gemini | Bancos de dados locais do Antigravity. Apenas contadores e datas/horários são lidos. |
| Nomes de projeto e modelo | Os mesmos registros locais do Claude Code e do Antigravity. Desativado até você ativar. Só o nome da pasta é guardado, não o caminho, e ele não sai do seu PC. |
| Nova versão | `api.github.com`, a cada 6 horas, ao abrir Configurações e ao clicar em “Buscar atualizações”. O zip vem de `github.com`, só se você clicar em “Atualizar”. Não envia dados seus; o GitHub vê seu IP, como qualquer site. |
| Avisar as IAs | Desativado por padrão; ativado em Configurações › Integrações. Adiciona hooks a `~/.claude/settings.json` ou `~/.gemini/config/hooks.json` (salvando antes `.aiquotabar.bak`), ou mantém `%APPDATA%\ai-quota-bar\ai-quotas.md` para outros editores, passando apenas porcentagens e horários de renovação. Removido ao desativar, revogar permissões ou desinstalar. |

A verificação de nova versão é a única que não pede permissão ao abrir: vem ativada e pode ser desativada em Configurações › Alertas.

O formato local do Antigravity e a consulta de limites do Claude não são documentados: uma atualização pode fazer esses dados deixarem de aparecer.

## Se a sessão do Claude expirar

Sem uma sessão ativa não é possível ler os limites. O cartão e o menu de clique direito passam a mostrar “Reconectar”: com um clique, o Claude Code envia uma mensagem mínima que renova a sessão. Exige o Claude Code instalado, consome muito pouca cota e pode iniciar a janela de 5 horas. Nunca é enviada sem o seu clique. Se isso não bastar, o login do Claude Code é aberto.

## Desenvolvimento

As instruções para compilar e publicar versões estão na seção [Development](../README.md#development) da versão em inglês.

## Créditos

Feito por [JordyJ0estar](https://github.com/JordyJ0estar). Partiu do widget em C#, no qual GonzaloCaroK criou o modo barra de tarefas em que a faixa se baseia.

## Licença

Você pode usar, modificar e compartilhar de graça, mas não vender, nem mesmo modificado: [MIT com Commons Clause](../LICENSE). Portá-lo para outra linguagem de programação, à mão ou com IA, conta como versão modificada: deve manter os créditos e não pode ser vendido. Os nomes e logotipos do Claude e do Gemini pertencem aos seus donos; este projeto não é afiliado à Anthropic nem ao Google.
