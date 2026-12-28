import 'dart:async';

import 'package:flutter/material.dart';

import 'colors.dart';
import 'session_layout.dart';

/// A sessão é sempre escura, no claro e no escuro: a tela do outro é que tem de aparecer.
class SessionColors {
  static const bar = Color(0xFF13201D);
  static const raised = Color(0xFF1F302C);
  static const line = Color(0xFF2E423D);
  static const ink = Color(0xFFF1F5F4);
  static const muted = Color(0xFFA5B5B1);
  static const danger = Color(0xFFFF9C92);
}

class SessionAction {
  const SessionAction(
    this.label,
    this.icon, {
    this.onTap,
    this.panel,
    this.active = false,
    this.danger = false,
    this.badge = 0,
  });
  final String label;
  final IconData icon;
  final VoidCallback? onTap;

  /// Abre um painel em vez de agir na hora.
  final WidgetBuilder? panel;
  final bool active, danger;

  /// Mensagens por ler.
  final int badge;
}

/// A moldura em volta da tela do outro: amarela, porque amarelo é "lá".
class SessionFrame extends StatefulWidget {
  const SessionFrame({
    super.key,
    required this.child,
    required this.title,
    this.titleStays = false,
    required this.actions,
    required this.fullscreen,
    required this.onExitFullscreen,
    this.left,
    this.right,
  });
  final Widget child;

  /// Colunas de ferramentas ao lado da imagem, de `kSessionRailWidth`.
  final Widget? left, right;
  final String title;

  /// O nome já está na aba. Fica na tela só o que muda o cuidado: tela escondida, só vendo.
  final bool titleStays;
  final List<SessionAction> actions;
  final bool fullscreen;
  final VoidCallback onExitFullscreen;

  @override
  State<SessionFrame> createState() => _SessionFrameState();
}

class _SessionFrameState extends State<SessionFrame> {
  String? _open;

  void _press(SessionAction action) {
    if (action.panel != null) {
      setState(() => _open = _open == action.label ? null : action.label);
    } else {
      setState(() => _open = null);
      action.onTap?.call();
    }
  }

  @override
  Widget build(BuildContext context) {
    final fullscreen = widget.fullscreen;
    final left = widget.left == null ? 0.0 : kSessionRailWidth;
    final right = widget.right == null ? 0.0 : kSessionRailWidth;
    final edge = fullscreen ? 0.0 : kSessionEdge;
    final open = widget.actions
        .where((a) => a.label == _open && a.panel != null)
        .firstOrNull;
    // A imagem fica sempre no mesmo lugar da árvore: trocar de lugar ao entrar em tela cheia
    // recriaria o motor de desenho e soltaria o teclado.
    return ColoredBox(
      color: SessionColors.bar,
      child: Column(children: [
        Expanded(
          child: Stack(children: [
            Positioned.fill(
              child: Padding(
                padding:
                    EdgeInsets.fromLTRB(edge + left, edge, edge + right, edge),
                child: widget.child,
              ),
            ),
            Positioned(
              left: left,
              top: 0,
              right: right,
              bottom: 0,
              child: IgnorePointer(
                child: DecoratedBox(
                  decoration: BoxDecoration(
                    border: Border.all(
                        color: AoLadoColors.there, width: kSessionEdge),
                  ),
                ),
              ),
            ),
            if (widget.left != null)
              Positioned(left: 0, top: 0, bottom: 0, child: widget.left!),
            if (widget.right != null)
              Positioned(right: 0, top: 0, bottom: 0, child: widget.right!),
            if (!fullscreen)
              Align(
                alignment: Alignment.topCenter,
                child: IgnorePointer(
                    child: _Label(widget.title, stays: widget.titleStays)),
              ),
            if (open != null) ...[
              // Clique fora fecha, e não chega ao computador de lá.
              Positioned.fill(
                child: MouseRegion(
                  child: GestureDetector(
                    behavior: HitTestBehavior.opaque,
                    onTap: () => setState(() => _open = null),
                  ),
                ),
              ),
              Positioned(
                left: 12,
                right: 12,
                top: fullscreen ? 56 : 12,
                bottom: 12,
                child: Align(
                  alignment:
                      fullscreen ? Alignment.topCenter : Alignment.bottomCenter,
                  child: PanelScope(
                    close: () => setState(() => _open = null),
                    child: Builder(builder: open.panel!),
                  ),
                ),
              ),
            ],
            if (fullscreen)
              Align(
                alignment: Alignment.topCenter,
                child: _FullscreenTab(
                  title: widget.title,
                  actions: widget.actions,
                  open: _open,
                  onPress: _press,
                  onExit: () {
                    setState(() => _open = null);
                    widget.onExitFullscreen();
                  },
                ),
              ),
          ]),
        ),
        if (!fullscreen)
          SizedBox(
            height: kSessionBarHeight,
            child: Center(
              child: SingleChildScrollView(
                scrollDirection: Axis.horizontal,
                padding: const EdgeInsets.symmetric(horizontal: 12),
                child: Row(children: [
                  for (final a in widget.actions) ...[
                    if (a.danger)
                      Container(
                          width: 1,
                          height: 36,
                          margin: const EdgeInsets.symmetric(horizontal: 4),
                          color: SessionColors.line),
                    _BarButton(a,
                        selected: _open == null ? a.active : _open == a.label,
                        onTap: () => _press(a)),
                  ],
                ]),
              ),
            ),
          ),
      ]),
    );
  }
}

/// Deixa o que está dentro do painel fechá-lo.
class PanelScope extends InheritedWidget {
  const PanelScope({super.key, required this.close, required super.child});
  final VoidCallback close;

  static void closeOf(BuildContext context) =>
      context.getInheritedWidgetOfExactType<PanelScope>()?.close();

  @override
  bool updateShouldNotify(PanelScope oldWidget) => false;
}

/// Aparece ao entrar e quando muda, e sai para não tapar o alto da tela de lá.
class _Label extends StatefulWidget {
  const _Label(this.text, {required this.stays});
  final String text;
  final bool stays;

  @override
  State<_Label> createState() => _LabelState();
}

class _LabelState extends State<_Label> {
  bool _shown = true;
  Timer? _timer;

  @override
  void initState() {
    super.initState();
    _show();
  }

  @override
  void didUpdateWidget(_Label old) {
    super.didUpdateWidget(old);
    if (old.text != widget.text || old.stays != widget.stays) _show();
  }

  @override
  void dispose() {
    _timer?.cancel();
    super.dispose();
  }

  void _show() {
    _timer?.cancel();
    _shown = true;
    if (!widget.stays) {
      _timer = Timer(const Duration(seconds: 5), () {
        if (mounted) setState(() => _shown = false);
      });
    }
  }

  @override
  Widget build(BuildContext context) => !_shown
      ? const SizedBox()
      : Container(
          constraints: const BoxConstraints(maxWidth: 640),
          padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 5),
          decoration: const BoxDecoration(
            color: AoLadoColors.there,
            borderRadius: BorderRadius.vertical(bottom: Radius.circular(10)),
          ),
          child: Text(widget.text,
              overflow: TextOverflow.ellipsis,
              style: const TextStyle(
                  color: AoLadoColors.onThere,
                  fontSize: 13,
                  fontWeight: FontWeight.w600)),
        );
}

class _BarButton extends StatelessWidget {
  const _BarButton(this.action, {required this.selected, required this.onTap});
  final SessionAction action;
  final bool selected;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final color = selected
        ? AoLadoColors.onThere
        : action.danger
            ? SessionColors.danger
            : SessionColors.ink;
    return Padding(
      padding: const EdgeInsets.symmetric(horizontal: 2),
      child: Semantics(
        button: true,
        selected: selected,
        child: SessionInk(
          selected: selected,
          raised: action.danger,
          onTap: onTap,
          child: Container(
            constraints: const BoxConstraints(minWidth: 64, minHeight: 54),
            padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 6),
            child: Column(
              mainAxisSize: MainAxisSize.min,
              mainAxisAlignment: MainAxisAlignment.center,
              children: [
                Badge(
                  isLabelVisible: action.badge > 0,
                  label: Text('${action.badge}'),
                  child: Icon(action.icon, size: 20, color: color),
                ),
                const SizedBox(height: 4),
                Text(action.label,
                    style: TextStyle(color: color, fontSize: 13)),
              ],
            ),
          ),
        ),
      ),
    );
  }
}

/// Em tela cheia, a barra vira uma lingueta no alto. Parada, encolhe para não tapar as abas de lá.
class _FullscreenTab extends StatefulWidget {
  const _FullscreenTab({
    required this.title,
    required this.actions,
    required this.open,
    required this.onPress,
    required this.onExit,
  });
  final String title;
  final List<SessionAction> actions;
  final String? open;
  final ValueChanged<SessionAction> onPress;
  final VoidCallback onExit;

  @override
  State<_FullscreenTab> createState() => _FullscreenTabState();
}

class _FullscreenTabState extends State<_FullscreenTab> {
  static const _rest = Duration(seconds: 3);
  bool _shown = true;
  Timer? _timer;

  @override
  void initState() {
    super.initState();
    _hideLater();
  }

  @override
  void dispose() {
    _timer?.cancel();
    super.dispose();
  }

  void _hideLater() {
    _timer?.cancel();
    _timer = Timer(_rest, () {
      if (mounted) setState(() => _shown = false);
    });
  }

  @override
  Widget build(BuildContext context) {
    final shown = _shown || widget.open != null;
    return MouseRegion(
      onEnter: (_) {
        _timer?.cancel();
        setState(() => _shown = true);
      },
      onExit: (_) => _hideLater(),
      child: GestureDetector(
        behavior: HitTestBehavior.opaque,
        onTap: () => setState(() => _shown = true),
        child: Container(
          key: const ValueKey('lingueta'),
          height: shown ? 44 : 8,
          // Sem largura escrita, a lingueta vazia se esticaria pela tela inteira.
          width: shown ? null : 160,
          padding: EdgeInsets.symmetric(horizontal: shown ? 12 : 0),
          decoration: const BoxDecoration(
            color: AoLadoColors.there,
            borderRadius: BorderRadius.vertical(bottom: Radius.circular(10)),
          ),
          child: !shown
              ? null
              : SingleChildScrollView(
                  scrollDirection: Axis.horizontal,
                  child: Row(mainAxisSize: MainAxisSize.min, children: [
                    Text(widget.title,
                        style: const TextStyle(
                            color: AoLadoColors.onThere,
                            fontWeight: FontWeight.w600)),
                    const SizedBox(width: 8),
                    for (final a in widget.actions)
                      IconButton(
                        tooltip: a.label,
                        icon:
                            Icon(a.icon, size: 20, color: AoLadoColors.onThere),
                        style: IconButton.styleFrom(
                            backgroundColor:
                                widget.open == a.label ? Colors.black12 : null),
                        onPressed: () => widget.onPress(a),
                      ),
                    TextButton.icon(
                      onPressed: widget.onExit,
                      icon: const Icon(Icons.fullscreen_exit,
                          size: 20, color: AoLadoColors.onThere),
                      label: const Text('Sair da tela cheia',
                          style: TextStyle(color: AoLadoColors.onThere)),
                    ),
                  ]),
                ),
        ),
      ),
    );
  }
}

/// O fundo de um botão da sessão. As cores de estado do tema do RustDesk são opacas e cobririam o
/// amarelo do que está escolhido.
class SessionInk extends StatelessWidget {
  const SessionInk({
    super.key,
    required this.selected,
    this.raised = false,
    required this.onTap,
    required this.child,
  });
  final bool selected, raised;
  final VoidCallback? onTap;
  final Widget child;

  @override
  Widget build(BuildContext context) {
    final touched = selected ? AoLadoColors.there : SessionColors.raised;
    final radius = BorderRadius.circular(10);
    return Material(
      color: selected
          ? AoLadoColors.there
          : raised
              ? SessionColors.raised
              : Colors.transparent,
      borderRadius: radius,
      child: InkWell(
        borderRadius: radius,
        hoverColor: touched,
        focusColor: touched,
        highlightColor: touched,
        splashFactory: NoSplash.splashFactory,
        onTap: onTap,
        child: child,
      ),
    );
  }
}
