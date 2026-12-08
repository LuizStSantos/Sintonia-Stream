# 0003 — Interface em egui com a identidade do Sintonia

**Contexto.** A interface precisa mostrar vídeo em tempo real (Preview, Output,
miniaturas), ser rápida e igual nos três sistemas, e ter a cara dos outros
produtos Sintonia.

**Decisão.** `eframe/egui` (0.38 hoje, começou na 0.37; renderer glow), layout de switcher (Preview |
transições | Output, entradas embaixo) e o tema do Sintonia: paleta do site
(escuro/claro), fontes Space Grotesk + IBM Plex embutidas, ícone oficial e
ícones vetoriais desenhados (sem depender de fontes de emoji).

**Consequências.**
- + Mesmo visual e base de código do Sintonia Teleprompter.
- + Texturas atualizadas só quando o quadro muda; sem dependências nativas além de OpenGL.
- − Widgets especiais (T-bar, medidores, caixas de entrada) são desenhados à mão (`widgets.rs`).
