import 'dart:async';
import 'dart:convert';
import 'dart:math' as math;
import 'dart:ui';

import 'package:flutter/foundation.dart';

/// Como o computador de lá diz que sabe mostrar marcas (`ao_lado::marks::SUPPORT`).
const kMarksSupport = 'ao_lado_marks';
const kMarkFadeAfter = Duration(seconds: 5);
const kMarkFadeFor = Duration(milliseconds: 500);

/// Os nomes vão no texto que o outro lado lê (`libs/ao_lado/src/marks.rs`).
enum MarkTool {
  pen,
  arrow,
  box,
  circle,
  highlight,
  number,
  text,
  cover,
  eraser
}

enum MarkInk {
  yellow(Color(0xFFF5B52E)),
  coral(Color(0xFFFF9C92)),
  white(Color(0xFFFFFFFF));

  const MarkInk(this.color);
  final Color color;
}

class Mark {
  Mark({
    required this.id,
    required this.tool,
    required this.ink,
    required this.width,
    required this.points,
    this.text = '',
    required this.fades,
  });
  final int id;
  final MarkTool tool;
  final MarkInk ink;
  final double width;
  final List<Offset> points;
  final String text;
  final bool fades;
  DateTime? done;

  bool get freehand => tool == MarkTool.pen || tool == MarkTool.highlight;

  double opacity(DateTime now) {
    final since = done;
    if (since == null || !fades) return 1;
    final fading = now.difference(since) - kMarkFadeAfter;
    return (1 - fading.inMilliseconds / kMarkFadeFor.inMilliseconds)
        .clamp(0.0, 1.0);
  }

  Map<String, Object> toJson() => {
        'op': 'put',
        'id': id,
        'tool': tool.name,
        'ink': ink.name,
        'width': width,
        'points': _points(points),
        'text': text,
        'fades': fades,
      };

  /// Se a borracha passou perto o bastante.
  bool touches(Offset at, double reach) {
    final near = reach + width;
    final a = points.first, b = points.last;
    switch (tool) {
      case MarkTool.pen || MarkTool.highlight || MarkTool.arrow:
        if (points.length == 1) return (a - at).distance <= near;
        for (var i = 1; i < points.length; i++) {
          if (_toSegment(at, points[i - 1], points[i]) <= near) return true;
        }
        return false;
      case MarkTool.box:
        final box = Rect.fromPoints(a, b);
        return box.inflate(near).contains(at) &&
            !box.deflate(near).contains(at);
      case MarkTool.circle || MarkTool.cover:
        return Rect.fromPoints(a, b).inflate(near).contains(at);
      case MarkTool.number:
        return (a - at).distance <= width * 3.5 + reach;
      case MarkTool.text:
        final size = width * 5;
        return Rect.fromLTWH(
                a.dx, a.dy, size * (text.length * 0.6 + 0.7), size * 1.7)
            .inflate(reach)
            .contains(at);
      case MarkTool.eraser:
        return false;
    }
  }
}

double _toSegment(Offset p, Offset a, Offset b) {
  final ab = b - a;
  final length = ab.distanceSquared;
  if (length == 0) return (p - a).distance;
  final t =
      (((p - a).dx * ab.dx + (p - a).dy * ab.dy) / length).clamp(0.0, 1.0);
  return (p - (a + ab * t)).distance;
}

double _round(double v) => (v * 10).roundToDouble() / 10;
List<List<double>> _points(Iterable<Offset> points) => [
      for (final p in points) [_round(p.dx), _round(p.dy)]
    ];

/// O que eu desenho: guarda para mostrar aqui e manda para lá. As posições são as da tela de lá.
class MarksController extends ChangeNotifier {
  MarksController(this._send, {DateTime Function()? clock})
      : _clock = clock ?? DateTime.now;
  final void Function(String) _send;
  final DateTime Function() _clock;

  static const _sendEvery = Duration(milliseconds: 30);
  static const _maxPoints = 4000;

  final _marks = <Mark>[];
  bool _active = false;
  MarkTool _tool = MarkTool.pen;
  MarkInk _ink = MarkInk.yellow;
  bool _fades = true;
  int _lastId = 0;
  Mark? _current;
  final _unsent = <Offset>[];
  bool _reshaped = false;
  Timer? _sending, _fading;

  bool get active => _active;
  MarkTool get tool => _tool;
  MarkInk get ink => _ink;
  bool get fades => _fades;
  bool get isEmpty => _marks.isEmpty;

  Iterable<(Mark, double)> get visible {
    final now = _clock();
    return _marks
        .map((m) => (m, m.opacity(now)))
        .where((entry) => entry.$2 > 0);
  }

  set tool(MarkTool value) => _set(() => _tool = value);
  set ink(MarkInk value) => _set(() => _ink = value);

  /// Vale para as próximas: apagar sozinho o que já está lá seria surpresa.
  set fades(bool value) => _set(() => _fades = value);

  void _set(VoidCallback change) {
    change();
    notifyListeners();
  }

  void _order(Map<String, Object> order) => _send(jsonEncode(order));

  void start() {
    if (_active) return;
    _active = true;
    _order({'op': 'start'});
    notifyListeners();
  }

  void stop() {
    if (!_active) return;
    up();
    _active = false;
    _order({'op': 'stop'});
    notifyListeners();
  }

  /// `scale`: quanto a tela de lá está reduzida aqui. O traço sai com a mesma grossura para mim.
  void down(Offset at, double scale) {
    if (!_active) return;
    up();
    if (_tool == MarkTool.eraser) return erase(at, 10 / scale);
    if (_tool == MarkTool.text) return;
    final number = _tool == MarkTool.number;
    final mark = _add(at, scale, text: number ? '${_nextNumber()}' : '');
    if (number) {
      _finish(mark);
    } else {
      _current = mark;
    }
    notifyListeners();
  }

  void move(Offset at, double scale) {
    if (!_active) return;
    if (_tool == MarkTool.eraser) return erase(at, 10 / scale);
    final mark = _current;
    if (mark == null) return;
    if (mark.freehand) {
      if (mark.points.length >= _maxPoints || at == mark.points.last) return;
      mark.points.add(at);
      _unsent.add(at);
    } else {
      mark.points
        ..length = 1
        ..add(at);
      _reshaped = true;
    }
    _sending ??= Timer(_sendEvery, _flush);
    notifyListeners();
  }

  void up() {
    final mark = _current;
    if (mark == null) return;
    _flush();
    _current = null;
    _finish(mark);
    notifyListeners();
  }

  void write(Offset at, double scale, String text) {
    final line = text.replaceAll(RegExp(r'[\x00-\x1F\x7F-\x9F]'), ' ').trim();
    if (!_active || line.isEmpty) return;
    _finish(_add(at, scale,
        text: String.fromCharCodes(line.runes.take(200)), tool: MarkTool.text));
    notifyListeners();
  }

  void erase(Offset at, double reach) {
    final hit = _marks.where((m) => m.touches(at, reach)).toList();
    for (final m in hit) {
      _remove(m);
    }
    if (hit.isNotEmpty) notifyListeners();
  }

  void undo() {
    up();
    if (_marks.isEmpty) return;
    _remove(_marks.last);
    notifyListeners();
  }

  void clear() {
    _current = null;
    _unsent.clear();
    _reshaped = false;
    _marks.clear();
    _order({'op': 'clear'});
    notifyListeners();
  }

  Mark _add(Offset at, double scale, {String text = '', MarkTool? tool}) {
    final mark = Mark(
      id: ++_lastId,
      tool: tool ?? _tool,
      ink: _ink,
      width: _round((4 / scale).clamp(3.0, 16.0)),
      points: [at],
      text: text,
      fades: _fades,
    );
    _marks.add(mark);
    _order(mark.toJson());
    return mark;
  }

  void _finish(Mark mark) {
    mark.done = _clock();
    _order({'op': 'done', 'id': mark.id});
    _scheduleFade();
  }

  void _remove(Mark mark) {
    _marks.remove(mark);
    _order({'op': 'remove', 'id': mark.id});
  }

  int _nextNumber() =>
      visible
          .map((e) => e.$1)
          .where((m) => m.tool == MarkTool.number)
          .fold(0, (top, m) => math.max(top, int.parse(m.text))) +
      1;

  void _flush() {
    _sending?.cancel();
    _sending = null;
    final mark = _current;
    if (mark == null) return;
    if (_unsent.isNotEmpty) {
      _order({'op': 'more', 'id': mark.id, 'points': _points(_unsent)});
      _unsent.clear();
    }
    if (_reshaped) {
      _reshaped = false;
      _order(mark.toJson());
    }
  }

  void _scheduleFade() {
    _fading?.cancel();
    _fading = null;
    final now = _clock();
    _marks.removeWhere((m) => m.opacity(now) == 0);
    Duration? next;
    for (final m in _marks) {
      final done = m.done;
      if (!m.fades || done == null) continue;
      var wait = done.add(kMarkFadeAfter).difference(now);
      if (wait < _sendEvery) wait = _sendEvery;
      if (next == null || wait < next) next = wait;
    }
    if (next == null) return;
    _fading = Timer(next, () {
      _scheduleFade();
      notifyListeners();
    });
  }

  @override
  void dispose() {
    _sending?.cancel();
    _fading?.cancel();
    super.dispose();
  }
}

/// Onde a tela de lá está nesta janela.
@immutable
class MarksGeometry {
  const MarksGeometry(
      {required this.remote, required this.scale, required this.offset});

  /// O pedaço da área de trabalho de lá que está aparecendo.
  final Rect remote;
  final double scale;

  /// Onde o canto dele cai aqui.
  final Offset offset;

  Offset toRemote(Offset local) => (local - offset) / scale + remote.topLeft;
  Offset toLocal(Offset there) => (there - remote.topLeft) * scale + offset;
  Rect get local => offset & (remote.size * scale);
}

/// A conta inversa da que o RustDesk faz para saber onde o mouse está
/// (`InputModel._handlePointerDevicePos`).
MarksGeometry marksGeometry({
  required Rect remote,
  required double scale,
  required Size window,

  /// Quanto rolou, de 0 a 1. `null`: a imagem anda com o mouse e a posição vem em `moved`.
  required Offset? scrolled,
  required Offset moved,
}) {
  final image = remote.size * scale;
  return MarksGeometry(
    remote: remote,
    scale: scale,
    offset: scrolled == null
        ? moved
        : Offset(
            math.max(0, (window.width - image.width) / 2) -
                image.width * scrolled.dx,
            math.max(0, (window.height - image.height) / 2) -
                image.height * scrolled.dy),
  );
}
