import 'dart:convert';
import 'dart:io';

import 'package:flutter/gestures.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_hbb/ao_lado/marks.dart';
import 'package:flutter_hbb/ao_lado/marks_view.dart';
import 'package:flutter_hbb/ao_lado/session_frame.dart';
import 'package:flutter_hbb/ao_lado/session_layout.dart';
import 'package:flutter_test/flutter_test.dart';

void main() {
  late List<String> sent;
  late DateTime now;
  late MarksController marks;
  List<Map<String, dynamic>> orders([String? op]) => [
        for (final s in sent)
          if (op == null || jsonDecode(s)['op'] == op) jsonDecode(s)
      ];

  setUp(() {
    sent = [];
    now = DateTime(2027);
    marks = MarksController(sent.add, clock: () => now);
  });
  tearDown(() => marks.dispose());

  /// O mesmo arquivo é lido pelo outro lado (`reads_what_the_screen_sends`, em Rust).
  test('manda exatamente o que o outro lado lê', () {
    marks.start();
    marks.down(const Offset(10, 20), 1);
    marks.move(const Offset(14, 26), 1);
    marks.up();
    marks
      ..tool = MarkTool.number
      ..ink = MarkInk.coral
      ..fades = false
      ..down(const Offset(100, 50), 1)
      ..undo()
      ..clear()
      ..stop();
    final expected = File('../libs/ao_lado/fixtures/marks.jsonl')
        .readAsStringSync()
        .trim()
        .split('\n');
    expect(sent, expected);
  });

  test('parado não desenha nem manda nada', () {
    marks
      ..down(Offset.zero, 1)
      ..move(const Offset(5, 5), 1)
      ..up();
    expect(sent, isEmpty);
    expect(marks.isEmpty, isTrue);
  });

  testWidgets('junta os pontos em vez de mandar um a um', (tester) async {
    marks
      ..start()
      ..fades = false
      ..down(Offset.zero, 1);
    for (var i = 1; i <= 50; i++) {
      marks.move(Offset(i * 1.0, 0), 1);
    }
    expect(orders('more'), isEmpty);
    await tester.pump(const Duration(milliseconds: 40));
    expect(orders('more').single['points'], hasLength(50));
    marks.up();
    expect(orders('more'), hasLength(1));
    expect(orders('done'), hasLength(1));
  });

  testWidgets('some cinco segundos depois de soltar', (tester) async {
    marks
      ..start()
      ..tool = MarkTool.box
      ..down(Offset.zero, 1)
      ..move(const Offset(50, 50), 1)
      ..up();
    now = now.add(const Duration(milliseconds: 5250));
    expect(marks.visible.single.$2, closeTo(0.5, 0.01));
    await tester.pump(const Duration(seconds: 5));
    now = now.add(const Duration(seconds: 1));
    await tester.pump(const Duration(milliseconds: 40));
    expect(marks.isEmpty, isTrue);
  });

  test('a numeração segue o que está na tela', () {
    marks
      ..start()
      ..fades = false
      ..tool = MarkTool.number
      ..down(Offset.zero, 1)
      ..down(const Offset(50, 0), 1)
      ..undo()
      ..down(const Offset(80, 0), 1);
    expect([for (final m in marks.visible) m.$1.text], ['1', '2']);
    marks
      ..clear()
      ..down(Offset.zero, 1);
    expect(marks.visible.single.$1.text, '1');
  });

  test('a borracha apaga onde passa, e o quadrado é oco', () {
    marks
      ..start()
      ..fades = false
      ..tool = MarkTool.box
      ..down(Offset.zero, 1)
      ..move(const Offset(200, 200), 1)
      ..up()
      ..tool = MarkTool.eraser
      ..down(const Offset(100, 100), 1);
    expect(marks.isEmpty, isFalse);
    marks.move(const Offset(200, 100), 1);
    expect(marks.isEmpty, isTrue);
    expect(orders('remove'), hasLength(1));
  });

  test('com a tela de lá reduzida, o traço continua visível aqui', () {
    marks
      ..start()
      ..down(Offset.zero, 0.5)
      ..up();
    expect(marks.visible.single.$1.width, 8);
  });

  group('onde a tela de lá está', () {
    const remote = Rect.fromLTWH(-1920, 0, 1920, 1080);
    test('centralizada, num monitor à esquerda', () {
      final g = marksGeometry(
          remote: remote,
          scale: 0.5,
          window: const Size(1000, 600),
          scrolled: Offset.zero,
          moved: Offset.zero);
      expect(g.local, const Rect.fromLTWH(20, 30, 960, 540));
      expect(g.toRemote(const Offset(20, 30)), const Offset(-1920, 0));
      expect(g.toLocal(g.toRemote(const Offset(333, 222))),
          const Offset(333, 222));
    });
    test('em tamanho real, rolada', () {
      final g = marksGeometry(
          remote: remote,
          scale: 1,
          window: const Size(960, 540),
          scrolled: const Offset(0.5, 0.25),
          moved: Offset.zero);
      expect(g.toRemote(Offset.zero), const Offset(-960, 270));
    });
    test('em tamanho real, andando com o mouse', () {
      final g = marksGeometry(
          remote: remote,
          scale: 1,
          window: const Size(960, 540),
          scrolled: null,
          moved: const Offset(-100, -40));
      expect(g.toRemote(Offset.zero), const Offset(-1820, 40));
    });
  });

  group('na tela', () {
    late int clicks;
    Future<void> open(WidgetTester tester) async {
      clicks = 0;
      tester.view.physicalSize = const Size(1200, 800);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      marks.fades = false;
      await tester.pumpWidget(MaterialApp(
        home: Scaffold(
          body: ListenableBuilder(
            listenable: marks,
            builder: (context, _) => SessionFrame(
              title: 'Desenhando em SERVIDOR',
              fullscreen: false,
              onExitFullscreen: () {},
              left: marks.active ? MarksToolRail(marks) : null,
              right:
                  marks.active ? MarksOptionsRail(marks, onPhoto: () {}) : null,
              actions: [
                SessionAction('Marcar', Icons.draw, onTap: marks.start)
              ],
              child: Stack(children: [
                Positioned.fill(
                  child: GestureDetector(
                    behavior: HitTestBehavior.opaque,
                    onTap: () => clicks++,
                  ),
                ),
                if (marks.active)
                  Positioned.fill(
                    child: MarksLayer(
                      marks: marks,
                      geometry: () => const MarksGeometry(
                          remote: Rect.fromLTWH(0, 0, 800, 600),
                          scale: 1,
                          offset: Offset(10, 10)),
                    ),
                  ),
              ]),
            ),
          ),
        ),
      ));
      await tester.tap(find.text('Marcar'));
      await tester.pump();
      await tester.pump();
    }

    /// O canto da imagem na janela.
    const corner =
        Offset(kSessionRailWidth + kSessionEdge + 10,
            kSessionLabelHeight + kSessionEdge + 10);

    testWidgets('o clique vira marca e não chega lá', (tester) async {
      await open(tester);
      await tester.tap(find.text('Quadrado'));
      final g = await tester.startGesture(corner + const Offset(100, 100),
          kind: PointerDeviceKind.mouse);
      await g.moveTo(corner + const Offset(200, 160));
      await g.up();
      await tester.pump();
      expect(clicks, 0);
      expect(marks.visible.single.$1.points,
          const [Offset(100, 100), Offset(200, 160)]);
    });

    testWidgets('arrastar para fora para na beirada', (tester) async {
      await open(tester);
      final g = await tester.startGesture(corner + const Offset(790, 100),
          kind: PointerDeviceKind.mouse);
      await g.moveTo(const Offset(1190, 100));
      await g.up();
      expect(marks.visible.single.$1.points.last.dx, 800);
    });

    testWidgets('botão direito não desenha', (tester) async {
      await open(tester);
      await tester.tapAt(corner + const Offset(50, 50),
          buttons: kSecondaryButton, kind: PointerDeviceKind.mouse);
      expect(marks.isEmpty, isTrue);
    });

    testWidgets('escreve, e Esc desiste do texto antes de sair',
        (tester) async {
      await open(tester);
      await tester.tap(find.text('Texto'));
      await tester.pump();
      await tester.tapAt(corner + const Offset(50, 50));
      await tester.pump();
      await tester.enterText(find.byType(TextField), 'Clique aqui');
      await tester.testTextInput.receiveAction(TextInputAction.done);
      await tester.pump();
      expect(marks.visible.single.$1.text, 'Clique aqui');
      expect(find.byType(TextField), findsNothing);

      await tester.tapAt(corner + const Offset(50, 200));
      await tester.pump();
      await tester.enterText(find.byType(TextField), 'nada');
      await tester.sendKeyEvent(LogicalKeyboardKey.escape);
      await tester.pump();
      expect(find.byType(TextField), findsNothing);
      expect(marks.visible, hasLength(1));
      expect(marks.active, isTrue);

      await tester.sendKeyEvent(LogicalKeyboardKey.escape);
      await tester.pump();
      expect(marks.active, isFalse);
      expect(find.text('Caneta'), findsNothing);
    });

    testWidgets('janela baixa não estoura', (tester) async {
      await open(tester);
      tester.view.physicalSize = const Size(700, 330);
      await tester.pump();
      expect(tester.takeException(), isNull);
    });
  });
}
