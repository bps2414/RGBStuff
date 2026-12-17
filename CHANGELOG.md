# RGBStuff 1.0.1

[Download](https://github.com/bps2414/RGBStuff/releases/tag/v1.0.1) · [Diff](https://github.com/bps2414/RGBStuff/compare/v1.0.0...v1.0.1)

**Português** — Para evitar apagões no Aula F75 HE via USB, o RGBStuff reenvia as cores por tecla após 250 ms sem novos quadros. Isso mantém o Ambilight ativo em cenas paradas. Cor uniforme, desligamento e animações do firmware continuam com o comportamento anterior.

**English** — To prevent brief blackouts on the wired Aula F75 HE, RGBStuff resends per-key colors after 250 ms without a new frame. This keeps Ambilight streaming during still scenes. Solid colors, lights off and firmware animations retain their previous behavior.

# RGBStuff 1.0.0

[Português](#português) · [English](#english) · [Download](https://github.com/bps2414/RGBStuff/releases/tag/v1.0.0) · [Diff](https://github.com/bps2414/RGBStuff/compare/v0.4.0...v1.0.0)

## Português

**Atualize pela 0.4.0** em Configurações → Atualizações → Procurar agora. A migração preserva perfis e regras e cria `config.toml.pre-v3` ao lado da configuração original.

### Jogos e desempenho

- O Econômico automático reconhece jogos em foco e permite adicionar executáveis. Ao sair do jogo, aguarda 10 segundos. O gatilho de CPU entra a partir de 80% por 3 segundos e sai abaixo de 60% por 15 segundos.
- A opção **Manter o Ambilight ao jogar** vem ligada. Ela preserva o Ambilight escolhido mesmo com uma regra de troca de perfil. Regras de desligamento continuam valendo.
- O Ambilight reduz a imagem na GPU quando disponível e reaproveita cálculos. A memória RGB recebe menos comandos repetidos. A prévia pausa ao minimizar.

| Modo | Cálculo das cores em 12 s de movimento simulado | Diferença de tempo |
|---|---:|---:|
| 0.4.0 | 386,78 ms | Referência |
| Econômico | 137,81 ms | −64,4% |
| Equilibrado | 272,32 ms | −29,6% |
| Fluido | 404,71 ms | +4,6% |

Com imagem parada, o tempo caiu de 379,94 ms para 5,11 ms no Econômico (−98,7%). O teste isolou o cálculo das cores. Captura, envio aos dispositivos e FPS dos jogos ficaram fora da medição.

### Perfis e correções

- Crie, renomeie, duplique e exclua perfis. Experimente 24 presets, marque favoritos e salve os seus. Use **Salvar**, **Salvar como** ou **Desfazer** para concluir uma prévia.
- Desligar preserva o perfil escolhido. Bloqueio, inatividade e regras temporárias ficam separados das preferências salvas.
- Correções no limite de brilho noturno, na reconexão do teclado e na recuperação após falhas de escrita. Erros ao salvar ficam visíveis.

## English

**Upgrade from 0.4.0** through Settings → Updates → Check now. Migration keeps profiles and rules and writes `config.toml.pre-v3` beside the original configuration.

- Auto Eco detects focused games and supports custom executables. It waits 10 seconds after leaving a game. CPU load triggers Eco at 80% for 3 seconds and releases it below 60% for 15 seconds.
- **Keep Ambilight while gaming** is enabled by default. Power-off rules still apply. Studio pauses preview traffic when minimized.
- Ambilight uses GPU downsampling where supported and reuses color calculations. RGB memory skips redundant writes.
- Create, rename, duplicate and delete profiles. Preview 24 presets, star favorites, save personal presets and undo changes. Power and temporary rules are separate from saved profiles.
- Fixes cover night brightness limits, keyboard reconnection, failed device writes and configuration errors.

In 12 seconds of simulated motion, color processing took 64.4% less time in Eco, 29.6% less in Balanced and 4.6% more in Smooth than in 0.4.0. Eco took 98.7% less time on a still image. These timings exclude capture, device writes and game FPS.
