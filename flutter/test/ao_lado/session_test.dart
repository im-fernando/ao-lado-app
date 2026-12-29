import 'package:flutter/material.dart';
import 'package:flutter_hbb/ao_lado/session_frame.dart';
import 'package:flutter_hbb/ao_lado/session_layout.dart';
import 'package:flutter_hbb/ao_lado/session_panels.dart';
import 'package:flutter_test/flutter_test.dart';

/// O que o painel de privacidade da sessão mostra, sem o motor.
Widget privacy({ValueChanged<bool>? onHide}) =>
    SessionPanel(title: 'Privacidade', children: [
      SwitchRow('Bloquear mouse e teclado de lá',
          icon: Icons.keyboard_outlined,
          detail: 'Ninguém mexe junto com você',
          value: true,
          onChanged: (_) {}),
      SwitchRow('Esconder a tela de lá',
          icon: Icons.visibility_off_outlined,
          detail: 'Quem está lá não vê o que você faz',
          value: false,
          onChanged: onHide),
      const PanelHeading('Outras opções'),
      ActionRow('Foto da tela',
          icon: Icons.photo_camera_outlined, onTap: () {}),
    ]);

List<SessionAction> bar(
        {VoidCallback? onFull,
        VoidCallback? onClose,
        ValueChanged<bool>? onHide}) =>
    [
      SessionAction('Controlar', Icons.near_me_outlined,
          active: true, onTap: () {}),
      SessionAction('Teclado', Icons.keyboard_outlined,
          panel: (_) => const SessionPanel(title: 'Teclado', children: [])),
      SessionAction('Arquivos', Icons.folder_outlined, onTap: () {}),
      SessionAction('Conversa', Icons.chat_bubble_outline,
          badge: 2,
          panel: (_) => const SessionPanel(title: 'Conversa', children: [])),
      SessionAction('Telas (2)', Icons.monitor,
          panel: (_) => SessionPanel(title: 'Monitores de lá', children: [
                MonitorMap(monitors: const [
                  Rect.fromLTWH(0, 0, 1920, 1080),
                  Rect.fromLTWH(1920, 0, 1366, 768),
                ], current: 0, onTap: (_) {}),
              ])),
      SessionAction('Tamanho', Icons.zoom_in,
          panel: (_) => const SessionPanel(title: 'Tamanho', children: [])),
      SessionAction('Tela cheia', Icons.fullscreen, onTap: onFull),
      SessionAction('Mais', Icons.more_horiz,
          panel: (_) => privacy(onHide: onHide)),
      SessionAction('Encerrar', Icons.close, danger: true, onTap: onClose),
    ];

void main() {
  late int remoteTaps;
  final remote = GlobalKey();

  Future<void> open(WidgetTester tester,
      {bool fullscreen = false,
      List<SessionAction>? actions,
      VoidCallback? onExit,
      Rect? image,
      Size size = const Size(1200, 800)}) async {
    remoteTaps = 0;
    tester.view.physicalSize = size;
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    addTearDown(() => tester.pumpWidget(const SizedBox()));
    await tester.pumpWidget(MaterialApp(
      home: Scaffold(
        body: SessionFrame(
          title: 'Você está em RECEPÇÃO-02',
          image: image == null ? null : () => image,
          actions: actions ?? bar(),
          fullscreen: fullscreen,
          onExitFullscreen: onExit ?? () {},
          child: GestureDetector(
            key: remote,
            behavior: HitTestBehavior.opaque,
            onTap: () => remoteTaps++,
            child:
                const ColoredBox(color: Colors.blue, child: SizedBox.expand()),
          ),
        ),
      ),
    ));
  }

  testWidgets('a imagem ocupa exatamente o que o motor calcula',
      (tester) async {
    await open(tester);
    expect(
        tester.getRect(find.byKey(remote)),
        const Rect.fromLTRB(
            kSessionEdge,
            kSessionEdge + kSessionLabelHeight,
            1200 - kSessionEdge,
            800 - kSessionBarHeight - kSessionEdge));
    await open(tester, fullscreen: true);
    expect(tester.getRect(find.byKey(remote)),
        const Rect.fromLTWH(0, 0, 1200, 800));
    await tester.pumpWidget(const SizedBox());
  });

  testWidgets('os botões não encostam na borda da barra', (tester) async {
    await open(tester);
    final button = find.ancestor(
        of: find.text('Encerrar'), matching: find.byType(InkWell));
    expect(tester.getSize(button).height, lessThan(kSessionBarHeight - 8));
  });

  testWidgets('entrar em tela cheia não recria a imagem', (tester) async {
    await open(tester);
    final before = remote.currentContext;
    await open(tester, fullscreen: true);
    expect(remote.currentContext, same(before));
    await tester.pumpWidget(const SizedBox());
  });

  testWidgets('com o painel aberto, o clique fora fecha e não chega lá',
      (tester) async {
    await open(tester);
    await tester.tapAt(const Offset(200, 200));
    expect(remoteTaps, 1);
    await tester.tap(find.text('Mais'));
    await tester.pump();
    expect(find.text('Privacidade'), findsOneWidget);
    await tester.tapAt(const Offset(200, 200));
    await tester.pump();
    expect(remoteTaps, 1);
    expect(find.text('Privacidade'), findsNothing);
  });

  testWidgets('a chave age uma vez, e o painel fica aberto', (tester) async {
    final hides = <bool>[];
    await open(tester, actions: bar(onHide: hides.add));
    await tester.tap(find.text('Mais'));
    await tester.pump();
    await tester.tap(find.text('Esconder a tela de lá'));
    await tester.pumpAndSettle();
    expect(hides, [true]);
    expect(find.text('Privacidade'), findsOneWidget);
  });

  testWidgets('ação do painel fecha o painel', (tester) async {
    await open(tester);
    await tester.tap(find.text('Mais'));
    await tester.pump();
    await tester.tap(find.text('Foto da tela'));
    await tester.pump();
    expect(find.text('Privacidade'), findsNothing);
  });

  testWidgets('em tela cheia a lingueta encolhe sozinha e volta com o mouse',
      (tester) async {
    var exits = 0;
    await open(tester, fullscreen: true, onExit: () => exits++);
    expect(find.text('Sair da tela cheia'), findsOneWidget);
    await tester.pump(const Duration(seconds: 4));
    expect(find.text('Sair da tela cheia'), findsNothing);
    final tab = find.byKey(const ValueKey('lingueta'));
    expect(tester.getSize(tab), const Size(160, 8));
    await tester.tap(tab);
    await tester.pump();
    await tester.tap(find.text('Sair da tela cheia'));
    expect(exits, 1);
    await tester.pumpWidget(const SizedBox());
  });

  testWidgets('a moldura é justa na imagem, com o nome sempre preso nela',
      (tester) async {
    final frame = find.byKey(const ValueKey('moldura'));
    final name = find.text('Você está em RECEPÇÃO-02');
    // A imagem não enche a janela: sobra em cima e embaixo.
    await open(tester, image: const Rect.fromLTWH(0, 100, 1194, 500));
    await tester.pump(const Duration(seconds: 10));
    final origin = tester.getTopLeft(find.byKey(remote));
    final shown = const Rect.fromLTWH(0, 100, 1194, 500).shift(origin);
    expect(tester.getRect(frame), shown.inflate(kSessionEdge));
    expect(tester.getRect(name).bottom, lessThan(shown.top));
    expect(tester.getRect(name).top,
        greaterThan(shown.top - kSessionEdge - kSessionLabelHeight));
    expect(tester.getCenter(name).dx, closeTo(shown.center.dx, 20));

    // Ampliada, passa da janela: a moldura para na beirada.
    await open(tester, image: const Rect.fromLTWH(-300, -300, 3000, 3000));
    expect(tester.getRect(frame),
        tester.getRect(find.byKey(remote)).inflate(kSessionEdge));
    expect(tester.getRect(name).top, greaterThanOrEqualTo(0));
  });

  testWidgets('janela pequena não estoura', (tester) async {
    await open(tester, size: const Size(480, 360));
    await tester.tap(find.text('Teclado'));
    await tester.pump();
    expect(tester.takeException(), isNull);
  });

  test('a resolução escolhida cabe no meu monitor', () {
    const all = [(1920, 1080), (1366, 768), (1600, 900), (2560, 1440)];
    expect(bestResolution(all, 1920, 1200), (1920, 1080));
    expect(bestResolution(all, 1500, 1000), (1366, 768));
    expect(bestResolution(all, 800, 600), null);
  });

  test('conexão em palavras, tempo em horas', () {
    expect(connectionQuality(null), 'Medindo a conexão');
    expect(connectionQuality(40), 'Conexão boa');
    expect(connectionQuality(120), 'Conexão razoável');
    expect(connectionQuality(400), 'Conexão lenta');
    expect(
        elapsed(const Duration(hours: 1, minutes: 2, seconds: 3)), '01:02:03');
  });
}
