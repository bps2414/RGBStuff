<p align="center">
  <img src="docs/brand/logo.png" alt="Logo do RGBStuff" width="96" height="96">
</p>

<h1 align="center">RGBStuff</h1>

<p align="center"><strong>Um app pequeno para todo o RGB da sua mesa.</strong><br>Fans, RAM e teclado num só canvas de luz, bateria do mouse e do headset na bandeja e modo Econômico automático para jogos.</p>

<p align="center">
  <a href="https://github.com/bps2414/RGBStuff/releases/latest"><strong>Baixar</strong></a> ·
  <a href="#como-funciona">Como funciona</a> ·
  <a href="#hardware-suportado">Hardware</a> ·
  <a href="#perguntas-frequentes">FAQ</a> ·
  <a href="README.md">English</a>
</p>

<p align="center">
  <a href="https://github.com/bps2414/RGBStuff/releases/latest"><img src="https://img.shields.io/github/v/release/bps2414/RGBStuff?label=release&color=24292f" alt="Última versão"></a>
  <a href="https://github.com/bps2414/RGBStuff/releases"><img src="https://img.shields.io/github/downloads/bps2414/RGBStuff/total?color=24292f" alt="Downloads"></a>
  <img src="https://img.shields.io/badge/testado_em-Windows_11-24292f" alt="Testado em Windows 11">
  <img src="https://img.shields.io/badge/feito_com-Rust%20%2B%20Tauri%202-24292f" alt="Feito com Rust e Tauri 2">
  <a href="LICENSE"><img src="https://img.shields.io/badge/licen%C3%A7a-MIT-24292f" alt="Licença MIT"></a>
</p>

## Novidades da 1.0.1

**Aula F75 HE.** O RGBStuff agora reenvia as cores por tecla via USB em cenas paradas para evitar apagões.

**Jogue com o Ambilight ligado.** O modo Econômico entra automaticamente em jogos como Valorant, Roblox e CS2 ou quando a CPU fica sobrecarregada. Ao minimizar o Studio, a prévia pausa e as luzes continuam funcionando.

Em 12 segundos de movimento simulado, o cálculo das cores levou **138 ms no Econômico**, contra **387 ms na 0.4.0**. São 64% menos tempo nessa etapa. [Veja os resultados dos três modos e as mudanças nos perfis](CHANGELOG.md).

**Já usa a 0.4.0?** Abra **Configurações → Atualizações → Procurar agora** ou [baixe a 1.0.1](https://github.com/bps2414/RGBStuff/releases/tag/v1.0.1). A migração cria uma cópia da configuração antiga.

![RGBStuff Studio com o preset Synthwave aplicado](docs/images/studio-effects.png)

## Por que o RGBStuff

- **Um app no lugar de quatro.** Cada hub de fabricante quer seu próprio ícone na bandeja, serviço e atualizador. O RGBStuff controla o ARGB da placa-mãe, a RAM e o teclado num único processo em Rust.
- **Iluminação estática sob demanda.** Com cor sólida, gradiente ou luzes desligadas, o motor para de gerar quadros após enviar a mudança.
- **Mora na bandeja.** Fechar a janela destrói ela e devolve a memória do WebView2; a iluminação continua. Um clique no ícone traz tudo de volta.
- **O setup inteiro vira uma imagem só.** Os efeitos são desenhados num canvas 2D e cada LED pega a cor do ponto onde está, então uma onda atravessa de verdade dos fans até o teclado.

## Como funciona

1. **Instale** o `RGBStuff_<versão>_x64-setup.exe`. Não precisa de administrador nem de baixar o runtime do Visual C++.
2. Em **Efeitos**, experimente um preset no perfil atual. **Salvar** mantém a mudança após sair, **Desfazer** restaura o perfil e **Salvar como** cria outro perfil.
3. **Posicione** os dispositivos no **Canvas** para os efeitos passarem pela mesa do jeito que estão na vida real.
4. **Esqueça dele.** Ligue *Ligar junto com o PC* em **Configurações**: o RGBStuff abre escondido na bandeja e aplica a sua iluminação no boot.

![O canvas 2D com fans, RAM e teclado sobre um efeito plasma](docs/images/studio-canvas.png)

## Recursos

**Iluminação**
- 24 efeitos em quatro grupos: clássicos (sólido, gradiente, respiração, ciclo de cores, onda arco-íris, pulso duplo), movimento (cometa, neon, cruz colorida, catavento, convergência, fonte colorida, ondulação, plasma), natureza (aurora, luz estelar, nevasca, chuva, fogo, florescer, montanhas) e reativos (ambilight da tela, áudio, carga da CPU).
- 24 presets de fábrica e uma biblioteca de presets pessoais. A estrela coloca seus favoritos no início da lista e da bandeja.
- **Efeitos nativos do teclado.** O teclado pode rodar as animações do próprio firmware por perfil (18, inclusive as que reagem à digitação), com cor, cores aleatórias, velocidade e direção, sem hook de teclado.
- Crie, duplique e renomeie perfis. A energia é independente. Ao migrar, o app preserva seus perfis e regras e guarda uma cópia em `config.toml.pre-v3`.
- **Intensidade por dispositivo até 200%.** Acima de 100% vira boost: conteúdo escuro sobe até o máximo do LED sem mudar a cor, para fans ou RAM que parecem mais fracos que o resto.
- A própria interface brilha com a cor que os seus LEDs estão mostrando.

**Tela e som**
- Ambilight com corte de tarjas pretas, cor dominante viva e transições suaves. A captura da tela só roda com o Ambilight ativo.
- Espectro de áudio via loopback WASAPI, com picos caindo e brilho no grave. A captura para assim que você troca de efeito.

**Automações**
- **Econômico automático** em Configurações. Jogos em foco como Valorant, Roblox e CS2 ativam o modo até 10 s após perderem o foco. Adicione outros executáveis separados por vírgulas. O gatilho de CPU entra com pelo menos 80% por 3 s e sai abaixo de 60% por 15 s. O modo preferido volta quando ambos os gatilhos liberam.
- Os limites de motor, captura e RAM em Hz são 30/15/10 no Econômico, 60/30/15 no Equilibrado e 60/60/30 no Fluido. A taxa efetiva depende do hardware.
- **Manter o Ambilight ao jogar** preserva o Ambilight do perfil selecionado mesmo se houver uma regra para mudar de perfil no jogo. A regra continua salva. Desativar essa opção restaura a troca de perfil. Regras de desligamento continuam valendo.
- Apaga no Win+L e após inatividade, volta quando você volta.
- Modo noturno com limite de brilho próprio, avisado na barra de título enquanto está ativo.
- Notificação de bateria baixa do mouse e do headset.

**Dia a dia**
- Popover da bandeja: energia, brilho, perfis, presets e baterias.
- Menu da bandeja: perfis, brilho, ligar/desligar e sair, no mesmo idioma do app.
- O X manda para a bandeja ou encerra, você escolhe. Ctrl+1…5 troca de aba, Ctrl+Shift+L liga/desliga as luzes.
- Todas as janelas ficam sincronizadas: uma mudança na bandeja, no Studio ou numa automação aparece em todo lugar.

<p align="center"><img src="docs/images/tray-popover.png" alt="Popover da bandeja" width="340"></p>

## Instalação

1. Baixe o `RGBStuff_<versão>_x64-setup.exe` da [última versão](https://github.com/bps2414/RGBStuff/releases/latest).
2. Rode. Ele instala para o seu usuário em `%LOCALAPPDATA%`, cria o atalho no menu Iniciar e instala o WebView2 se o Windows não tiver.
3. Abra o **RGBStuff**. O Studio abre na primeira vez; depois ele pode iniciar direto na bandeja.

O SmartScreen pode avisar de editor desconhecido porque o instalador ainda não é assinado. Clique em **Mais informações → Executar assim mesmo**.

Desinstalar por **Configurações → Aplicativos** remove o app e a entrada de *Ligar junto com o PC*. Suas configurações ficam em `%APPDATA%\rgbstuff\RGBStuff\config\config.toml`.

## Hardware suportado

O RGBStuff fala com os dispositivos por drivers nativos pequenos: controladores ARGB da placa-mãe via USB HID, RAM RGB via SMBus (pelo [PawnIO](https://pawnio.eu), só endereços `0x70–0x77`), teclados com RGB por tecla via USB HID e telemetria de bateria de mouses e headsets sem fio.

Ele instala e roda em qualquer PC com Windows 11. Dispositivos sem driver simplesmente não aparecem, e o Canvas avisa quando nenhum dispositivo RGB foi encontrado.

**Testado em** Windows 11 com um controlador ASUS Aura USB ARGB, DDR4 RGB com controlador ENE, teclado Aula F75 HE, mouse Rapoo VT e headset MCHOSE V9 Pro 2. Windows 10 e outros dispositivos não foram testados; relatos são bem-vindos.

## Perguntas frequentes

**Meus fans ou a RAM parecem mais fracos que o teclado.**
Abra **Dispositivos** e suba a **Intensidade** desse dispositivo acima de 100%. Confira também a barra de título: um selo com lua quer dizer que o modo noturno está limitando o brilho agora.

**Cliquei no X e o app fechou.**
Desde a 0.2.0 o X manda o RGBStuff para a bandeja. Se preferir que ele encerre, mude em **Configurações → Ao clicar no X**.

**A RAM aparece desconectada.**
A RAM fica no SMBus, que precisa do driver [PawnIO](https://pawnio.eu) e de privilégio de administrador. Instale o PawnIO e rode o RGBStuff como administrador, ou inicie elevado o `rgb-smbus-svc.exe` (anexado em toda release).

**É seguro com anti-cheat e monitores de hardware?**
O RGBStuff não usa WinRing0. O acesso ao SMBus passa pelo PawnIO assinado, pega o mesmo mutex global de SMBus do HWiNFO, CPU-Z e AIDA64 e recusa qualquer endereço fora de `0x70–0x77`, então a SPD EEPROM (`0x50–0x57`) não pode ser tocada.

**Meu dispositivo não está na lista.**
Abra uma [issue](https://github.com/bps2414/RGBStuff/issues) com a saída de `cargo run -p hid-probe -- list`. Os drivers são módulos Rust pequenos e isolados em `crates/rgb-drivers`.

## Por dentro

Um app Tauri 2 com núcleo em Rust e interface em React 19. O motor desenha os efeitos num canvas de 128×72, amostra cada LED de forma bilinear, controla o ritmo de cada barramento conforme o modo de desempenho e pula frames que não mudaram. As janelas são criadas sob demanda e destruídas ao fechar; a thread do motor e a bandeja continuam rodando.

```text
crates/
  rgb-core        cores, config (TOML atômico), traits de dispositivo, importador de hubs
  rgb-engine      canvas, efeitos, ritmo de frames, repouso estático
  rgb-drivers     drivers nativos USB HID e SMBus
  rgb-capture     ambilight via DXGI, loopback WASAPI + FFT
  rgb-automation  bloqueio, suspensão, inatividade, horário noturno, app em foco
  rgb-smbus-svc   serviço SMBus elevado opcional (PawnIO)
apps/desktop      Tauri 2 + React 19 + Tailwind 4 + Radix UI + Zustand
tools/hid-probe   CLI de sondagem de hardware
```

Detalhes em [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).

### Compilando

Windows com Rust (MSVC) e [Bun](https://bun.sh):

```powershell
cd apps\desktop
bun install
bun tauri build      # instalador em target\release\bundle\nsis\
cargo test --workspace
```

`bun tauri dev` roda o app com hot reload; `bun run dev` sozinho mostra a interface no navegador com dispositivos de exemplo.

## Licença

MIT. Veja [LICENSE](LICENSE).

O RGBStuff é um projeto independente, sem vínculo com nenhum fabricante. Nomes de produtos aparecem só para descrever compatibilidade.

---

<p align="center">Se o RGBStuff substituiu um ou dois hubs no seu PC, uma ★ no repositório ajuda outras pessoas a encontrarem ele.</p>
