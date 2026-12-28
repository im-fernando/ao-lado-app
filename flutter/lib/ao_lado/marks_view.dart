import 'dart:math' as math;

import 'package:flutter/gestures.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';

import 'colors.dart';
import 'marks.dart';
import 'session_frame.dart';
import 'session_layout.dart';

/// Fica por cima da imagem enquanto se desenha: o clique para aqui e não chega lá.
class MarksLayer extends StatefulWidget {
  const MarksLayer(
      {super.key, required this.marks, required this.geometry, this.canvas});
  final MarksController marks;
  final MarksGeometry? Function() geometry;

  /// Avisa quando a imagem muda de lugar ou de tamanho.
  final Listenable? canvas;

  @override
  State<MarksLayer> createState() => _MarksLayerState();
}

class _MarksLayerState extends State<MarksLayer> {
  final _focus = FocusNode(debugLabel: 'marcar');
  final _text = TextEditingController();
  final _textFocus = FocusNode(debugLabel: 'texto da marca');
  Offset? _writingAt;

  MarksController get _marks => widget.marks;

  @override
  void initState() {
    super.initState();
    _marks.addListener(_toolChanged);
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted) _focus.requestFocus();
    });
  }

  @override
  void dispose() {
    _marks.removeListener(_toolChanged);
    _focus.dispose();
    _text.dispose();
    _textFocus.dispose();
    super.dispose();
  }

  void _toolChanged() {
    if (_writingAt != null && _marks.tool != MarkTool.text) _write();
  }

  void _write() {
    final at = _writingAt;
    final g = widget.geometry();
    if (at == null) return;
    setState(() => _writingAt = null);
    if (g != null) _marks.write(at, g.scale, _text.text);
    _text.clear();
    _focus.requestFocus();
  }

  void _down(PointerDownEvent e) {
    if (e.buttons != kPrimaryButton) return;
    final g = widget.geometry();
    if (g == null) return;
    if (_writingAt != null) _write();
    if (!g.local.contains(e.localPosition)) return;
    final at = g.toRemote(e.localPosition);
    if (_marks.tool == MarkTool.text) {
      setState(() => _writingAt = at);
      _textFocus.requestFocus();
      return;
    }
    _focus.requestFocus();
    _marks.down(at, g.scale);
  }

  /// Arrastou para fora da imagem: a marca para na beirada.
  void _move(PointerMoveEvent e) {
    final g = widget.geometry();
    if (g == null) return;
    final r = g.local;
    _marks.move(
        g.toRemote(Offset(e.localPosition.dx.clamp(r.left, r.right),
            e.localPosition.dy.clamp(r.top, r.bottom))),
        g.scale);
  }

  KeyEventResult _key(FocusNode _, KeyEvent e) {
    if (e is KeyDownEvent && e.logicalKey == LogicalKeyboardKey.escape) {
      if (_writingAt != null) {
        _text.clear();
        _write();
      } else {
        _marks.stop();
      }
    }
    // Nenhuma tecla passa daqui: sem isto o teclado chegaria lá.
    return _writingAt != null ? KeyEventResult.ignored : KeyEventResult.handled;
  }

  @override
  Widget build(BuildContext context) => Focus(
        focusNode: _focus,
        onKeyEvent: _key,
        child: ListenableBuilder(
          listenable: Listenable.merge([_marks, widget.canvas]),
          builder: (context, _) {
            final g = widget.geometry();
            final writing = _writingAt;
            return Stack(children: [
              Positioned.fill(
                child: MouseRegion(
                  cursor: _marks.tool == MarkTool.text
                      ? SystemMouseCursors.text
                      : SystemMouseCursors.precise,
                  child: Listener(
                    behavior: HitTestBehavior.opaque,
                    onPointerDown: _down,
                    onPointerMove: _move,
                    onPointerUp: (_) => _marks.up(),
                    onPointerCancel: (_) => _marks.up(),
                    child: g == null
                        ? null
                        : CustomPaint(
                            painter: MarksPainter(_marks.visible.toList(), g),
                            size: Size.infinite),
                  ),
                ),
              ),
              if (writing != null && g != null)
                Positioned(
                  left: g.toLocal(writing).dx,
                  top: g.toLocal(writing).dy,
                  width: 260,
                  child: Material(
                    color: _marks.ink.color,
                    borderRadius: BorderRadius.circular(6),
                    child: TextField(
                      controller: _text,
                      focusNode: _textFocus,
                      maxLength: 200,
                      cursorColor: AoLadoColors.onThere,
                      style: const TextStyle(
                          color: AoLadoColors.onThere,
                          fontSize: 18,
                          fontWeight: FontWeight.w700),
                      decoration: const InputDecoration(
                        hintText: 'Escreva e aperte Enter',
                        hintStyle: TextStyle(
                            color: Color(0xB33A2A06),
                            fontSize: 16,
                            fontWeight: FontWeight.w400),
                        counterText: '',
                        isDense: true,
                        filled: false,
                        border: InputBorder.none,
                        enabledBorder: InputBorder.none,
                        focusedBorder: InputBorder.none,
                        contentPadding:
                            EdgeInsets.symmetric(horizontal: 8, vertical: 8),
                      ),
                      onSubmitted: (_) => _write(),
                    ),
                  ),
                ),
            ]);
          },
        ),
      );
}

/// O mesmo desenho de `libs/ao_lado/src/marks/paint.rs`: mudou aqui, muda lá.
class MarksPainter extends CustomPainter {
  MarksPainter(this.marks, this.geometry);
  final List<(Mark, double)> marks;
  final MarksGeometry geometry;

  static const _dark = AoLadoColors.onThere;
  static const _cover = SessionColors.bar;

  @override
  void paint(Canvas canvas, Size size) {
    canvas.save();
    canvas.clipRect(geometry.local.intersect(Offset.zero & size));
    canvas.translate(geometry.offset.dx, geometry.offset.dy);
    canvas.scale(geometry.scale);
    canvas.translate(-geometry.remote.left, -geometry.remote.top);
    for (final (mark, opacity) in marks) {
      _paintMark(canvas, mark, opacity);
    }
    canvas.restore();
  }

  void _paintMark(Canvas canvas, Mark mark, double opacity) {
    final w = mark.width;
    final a = mark.points.first, b = mark.points.last;
    final color = mark.ink.color.withOpacity(opacity);
    final dark = _dark.withOpacity(opacity);
    final rect = Rect.fromPoints(a, b);

    void outlined(Path path) {
      canvas.drawPath(path, _stroke(dark, w * 1.6));
      canvas.drawPath(path, _stroke(color, w));
    }

    void plate(RRect r) {
      canvas.drawRRect(r, Paint()..color = color);
      canvas.drawRRect(r, _stroke(dark, w * 0.4));
    }

    switch (mark.tool) {
      case MarkTool.pen:
        outlined(_line(mark.points));
      case MarkTool.highlight:
        canvas.drawPath(_line(mark.points),
            _stroke(mark.ink.color.withOpacity(opacity * 0.4), w * 5));
      case MarkTool.arrow:
        if ((b - a).distance >= 1) outlined(_arrow(a, b, w));
      case MarkTool.box:
        if (_big(rect)) {
          outlined(Path()
            ..addRRect(
                RRect.fromRectAndRadius(rect, Radius.circular(w * 1.5))));
        }
      case MarkTool.circle:
        if (_big(rect)) outlined(Path()..addOval(rect));
      case MarkTool.cover:
        if (_big(rect)) {
          canvas.drawRect(rect, Paint()..color = _cover.withOpacity(opacity));
        }
      case MarkTool.number:
        final radius = w * 3.5;
        plate(RRect.fromRectAndRadius(
            Rect.fromCircle(center: a, radius: radius),
            Radius.circular(radius)));
        final text = _text(mark.text, radius * 1.2, dark);
        text.paint(canvas, a - Offset(text.width / 2, text.height / 2));
      case MarkTool.text:
        final size = w * 5, pad = size * 0.35;
        final text = _text(mark.text, size, dark);
        plate(RRect.fromRectAndRadius(
            Rect.fromLTWH(a.dx, a.dy, text.width + pad * 2, size + pad * 2),
            Radius.circular(size * 0.3)));
        text.paint(canvas, a + Offset(pad, pad + (size - text.height) / 2));
      case MarkTool.eraser:
        break;
    }
  }

  static bool _big(Rect r) => r.width >= 1 && r.height >= 1;

  static Paint _stroke(Color color, double width) => Paint()
    ..color = color
    ..style = PaintingStyle.stroke
    ..strokeWidth = width
    ..strokeCap = StrokeCap.round
    ..strokeJoin = StrokeJoin.round;

  static Path _line(List<Offset> points) {
    final path = Path()..moveTo(points.first.dx, points.first.dy);
    for (final p in points.skip(1)) {
      path.lineTo(p.dx, p.dy);
    }
    if (points.every((p) => p == points.first)) {
      path.lineTo(points.first.dx + 0.1, points.first.dy);
    }
    return path;
  }

  static Path _arrow(Offset from, Offset to, double width) {
    final d = to - from;
    final head = math.min(width * 5, d.distance * 0.6);
    final path = Path()
      ..moveTo(from.dx, from.dy)
      ..lineTo(to.dx, to.dy);
    for (final side in const [-0.5, 0.5]) {
      final back = to - Offset.fromDirection(d.direction + side, head);
      path
        ..moveTo(to.dx, to.dy)
        ..lineTo(back.dx, back.dy);
    }
    return path;
  }

  static TextPainter _text(String text, double size, Color color) =>
      TextPainter(
        text: TextSpan(
            text: text,
            style: TextStyle(
                color: color,
                fontFamily: 'Atkinson',
                fontSize: size,
                fontWeight: FontWeight.w700)),
        textDirection: TextDirection.ltr,
        maxLines: 1,
      )..layout();

  @override
  bool shouldRepaint(MarksPainter oldDelegate) => true;
}

/// As ferramentas, à esquerda.
class MarksToolRail extends StatelessWidget {
  const MarksToolRail(this.marks, {super.key});
  final MarksController marks;

  static const _tools = [
    (MarkTool.pen, 'Caneta', Icons.edit_outlined),
    (MarkTool.arrow, 'Seta', Icons.north_east),
    (MarkTool.box, 'Quadrado', Icons.crop_square),
    (MarkTool.circle, 'Círculo', Icons.circle_outlined),
    (MarkTool.highlight, 'Destaque', Icons.border_color_outlined),
    (MarkTool.number, 'Número', Icons.looks_one_outlined),
    (MarkTool.text, 'Texto', Icons.title),
    (MarkTool.cover, 'Cobrir', Icons.rectangle),
    (MarkTool.eraser, 'Borracha', Icons.auto_fix_normal_outlined),
  ];

  @override
  Widget build(BuildContext context) => _Rail(marks, [
        for (final (tool, label, icon) in _tools)
          _RailButton(label, icon,
              selected: marks.tool == tool, onTap: () => marks.tool = tool),
      ]);
}

/// Cor, sumir sozinho e desfazer, à direita.
class MarksOptionsRail extends StatelessWidget {
  const MarksOptionsRail(this.marks, {super.key, this.onPhoto});
  final MarksController marks;
  final VoidCallback? onPhoto;

  @override
  Widget build(BuildContext context) => _Rail(marks, [
        for (final (ink, name) in const [
          (MarkInk.yellow, 'Amarelo'),
          (MarkInk.coral, 'Coral'),
          (MarkInk.white, 'Branco'),
        ])
          Semantics(
            button: true,
            selected: marks.ink == ink,
            label: name,
            child: InkWell(
              customBorder: const CircleBorder(),
              onTap: () => marks.ink = ink,
              child: Container(
                width: 28,
                height: 28,
                margin: const EdgeInsets.all(4),
                decoration: BoxDecoration(
                  color: ink.color,
                  shape: BoxShape.circle,
                  border: Border.all(
                      color: SessionColors.bar,
                      width: marks.ink == ink ? 3 : 0),
                  boxShadow: marks.ink == ink
                      ? const [
                          BoxShadow(color: SessionColors.ink, spreadRadius: 2)
                        ]
                      : null,
                ),
              ),
            ),
          ),
        const SizedBox(height: 4),
        InkWell(
          onTap: () => marks.fades = !marks.fades,
          child: Column(children: [
            IgnorePointer(
              child: Switch(
                  value: marks.fades,
                  activeColor: Colors.white,
                  activeTrackColor: AoLadoColors.of(context).here,
                  materialTapTargetSize: MaterialTapTargetSize.shrinkWrap,
                  onChanged: (_) {}),
            ),
            const Text('Some em\n5 seg',
                textAlign: TextAlign.center,
                style: TextStyle(color: SessionColors.ink, fontSize: 12)),
          ]),
        ),
        const SizedBox(height: 6),
        _RailButton('Desfazer', Icons.undo,
            onTap: marks.isEmpty ? null : marks.undo),
        _RailButton('Limpar', Icons.delete_outline, onTap: marks.clear),
        if (onPhoto != null)
          _RailButton('Foto', Icons.photo_camera_outlined, onTap: onPhoto),
      ]);
}

class _Rail extends StatelessWidget {
  const _Rail(this.marks, this.children);
  final MarksController marks;
  final List<Widget> children;

  @override
  Widget build(BuildContext context) => SizedBox(
        width: kSessionRailWidth,
        child: Center(
          child: SingleChildScrollView(
            padding: const EdgeInsets.symmetric(vertical: 8),
            child: Material(
              color: Colors.transparent,
              child: Column(children: children),
            ),
          ),
        ),
      );
}

class _RailButton extends StatelessWidget {
  const _RailButton(this.label, this.icon, {this.selected = false, this.onTap});
  final String label;
  final IconData icon;
  final bool selected;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final color = selected
        ? AoLadoColors.onThere
        : onTap == null
            ? SessionColors.muted.withOpacity(0.5)
            : SessionColors.ink;
    return Padding(
      padding: const EdgeInsets.symmetric(horizontal: 4, vertical: 1),
      child: Semantics(
        button: true,
        selected: selected,
        child: SessionInk(
          selected: selected,
          onTap: onTap,
          child: Container(
            width: double.infinity,
            constraints: const BoxConstraints(minHeight: 48),
            padding: const EdgeInsets.symmetric(vertical: 4),
            child: Column(
              mainAxisSize: MainAxisSize.min,
              mainAxisAlignment: MainAxisAlignment.center,
              children: [
                Icon(icon, size: 19, color: color),
                const SizedBox(height: 2),
                Text(label, style: TextStyle(color: color, fontSize: 12)),
              ],
            ),
          ),
        ),
      ),
    );
  }
}
