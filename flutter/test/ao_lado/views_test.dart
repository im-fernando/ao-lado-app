import 'package:flutter/material.dart';
import 'package:flutter_hbb/ao_lado/brand.dart';
import 'package:flutter_hbb/ao_lado/code_view.dart';
import 'package:flutter_hbb/ao_lado/enter_steps.dart';
import 'package:flutter_hbb/ao_lado/files_view.dart';
import 'package:flutter_hbb/ao_lado/guest_view.dart';
import 'package:flutter_hbb/ao_lado/install_view.dart';
import 'package:flutter_hbb/ao_lado/theme.dart';
import 'package:flutter_test/flutter_test.dart';

Widget app(Widget child, {Brightness brightness = Brightness.light}) =>
    MaterialApp(
      debugShowCheckedModeBanner: false,
      theme: aoLadoTheme(ThemeData(
          useMaterial3: false, brightness: brightness, fontFamily: 'Atkinson')),
      home: Scaffold(body: child),
    );

GuestCard guest(GuestStage stage,
        {bool waitsPassword = false,
        List<String>? log,
        CompanyBrand? brand,
        bool hasBand = true,
        String code = '309371631',
        String name = 'Marina Duarte'}) =>
    GuestCard(
      name: name,
      code: code,
      brand: brand,
      hasBand: hasBand,
      kind: GuestKind.screen,
      stage: stage,
      waitsPassword: waitsPassword,
      permissions: [
        GuestPermission('Mexer no mouse e no teclado', Icons.near_me_outlined,
            detail: 'Sem isto, só olha',
            value: true,
            onChanged: (v) => log?.add('mouse $v')),
        GuestPermission('Desenhar na tela', Icons.draw_outlined,
            detail: 'Só aponta onde clicar', value: true, onChanged: (_) {}),
        GuestPermission('Copiar arquivos', Icons.folder_outlined,
            detail: 'Para cá e daqui', value: false, onChanged: (_) {}),
      ],
      actions: [
        GuestAction('Conversa', Icons.chat_bubble_outline, () {}, badge: 1)
      ],
      onAccept: () => log?.add('aceitou'),
      onRefuse: () => log?.add('recusou'),
      onRemove: () => log?.add('tirou'),
      onClose: () => log?.add('fechou'),
    );

CodeView code({
  TextEditingController? text,
  void Function(String, bool)? onEnter,
  ValueChanged<String>? onAsk,
}) =>
    CodeView(
      code: text ?? TextEditingController(),
      focus: FocusNode(),
      recent: const [
        RecentPeer(
            code: '482915307',
            name: 'RECEPÇÃO-02',
            system: 'Windows',
            online: true),
        RecentPeer(code: '206524240', name: '', system: 'Linux', online: false),
      ],
      onEnter: (c, {required files}) => onEnter?.call(c, files),
      onAsk: onAsk ?? (_) {},
      onForget: (_) {},
      status: const Text('Pronto para entrar e para receber'),
    );

FilesFrame files({VoidCallback? onSend}) => FilesFrame(
      there: 'RECEPÇÃO-02',
      localList: const SizedBox(),
      remoteList: const SizedBox(),
      sendCount: 2,
      bringCount: 0,
      onSend: onSend,
      onBring: null,
      transfers: TransferList([
        Transfer(
            name: 'Atualização NF-e 4.2.exe',
            bringing: false,
            stage: TransferStage.going,
            detail: '31 MB de 48 MB, 2,4 MB por segundo',
            progress: 0.64,
            onRemove: () {}),
        Transfer(
            name: 'Backup.zip',
            bringing: true,
            stage: TransferStage.paused,
            detail: 'Parado. Continua de onde parou.',
            progress: 0.2,
            onResume: () {},
            onRemove: () {}),
      ], there: 'RECEPÇÃO-02'),
    );

InstallView install({VoidCallback? onInstall}) => InstallView(
      path: TextEditingController(text: r'C:\Program Files\AoLado'),
      warning: const SizedBox(),
      options: [('Colocar no menu Iniciar', true, (_) {})],
      ready: true,
      busy: false,
      onPath: () {},
      onLicense: () {},
      onCancel: () {},
      onInstall: onInstall ?? () {},
      onRun: () {},
    );

void main() {
  void size(WidgetTester t, double w, double h) {
    t.view.physicalSize = Size(w, h);
    t.view.devicePixelRatio = 1;
    addTearDown(t.view.reset);
  }

  group('quem recebe', () {
    testWidgets('pergunta antes de deixar entrar', (t) async {
      size(t, 360, 600);
      final log = <String>[];
      await t.pumpWidget(app(guest(GuestStage.asking, log: log)));
      expect(find.text('Marina Duarte quer entrar neste computador'),
          findsOneWidget);
      expect(find.text('Foi você que pediu essa ajuda?'), findsOneWidget);
      await t.tap(find.text('Mexer no mouse e no teclado'));
      await t.tap(find.text('Deixar entrar'));
      await t.tap(find.text('Recusar'));
      expect(log, ['mouse false', 'aceitou', 'recusou']);
    });

    testWidgets('com senha, não há o que aceitar', (t) async {
      size(t, 360, 600);
      await t.pumpWidget(app(guest(GuestStage.asking, waitsPassword: true)));
      expect(find.text('Deixar entrar'), findsNothing);
      expect(find.text('Recusar'), findsOneWidget);
    });

    testWidgets('mostra quem está e deixa tirar, e diz quando saiu', (t) async {
      size(t, 360, 600);
      final log = <String>[];
      await t.pumpWidget(app(guest(GuestStage.inside, log: log)));
      expect(find.text('Marina Duarte está neste computador'), findsOneWidget);
      await t.tap(find.text('Tirar daqui'));
      expect(log, ['tirou']);
      await t.pumpWidget(app(guest(GuestStage.gone)));
      await t.pump(const Duration(seconds: 1));
      expect(find.text('Marina Duarte saiu'), findsOneWidget);
      expect(find.textContaining('menos de 1 minuto'), findsOneWidget);
      expect(find.text('Mexer no mouse e no teclado'), findsNothing);
    });

    testWidgets('com a marca, a janela é da empresa', (t) async {
      size(t, 360, 600);
      final brand = CompanyBrand.fromJson(
          {'version': 'v', 'name': 'JS System', 'color': '#0024a8'})!;
      await t.pumpWidget(
          app(guest(GuestStage.inside, brand: brand, code: 'navegador')));
      expect(find.text('JS System'), findsOneWidget);
      expect(find.text('Da JS System, pelo navegador'), findsOneWidget);
      // Com a faixa na janela, a ficha não repete.
      await t.pumpWidget(app(guest(GuestStage.inside,
          brand: brand, code: 'navegador', hasBand: false)));
      expect(find.byType(BrandBand), findsNothing);
      expect(find.text('Da JS System, pelo navegador'), findsOneWidget);
      // Sem marca cadastrada, nada de "navegador" como se fosse código.
      await t.pumpWidget(app(guest(GuestStage.inside, code: 'navegador')));
      expect(find.text('Pelo navegador'), findsOneWidget);
      expect(find.byType(BrandBand), findsNothing);
    });

    testWidgets('a faixa responde mesmo com a ficha trancada', (t) async {
      size(t, 360, 600);
      final brand =
          CompanyBrand.fromJson({'name': 'JS System', 'color': '#0024a8'})!;
      final done = <String>[];
      await t.pumpWidget(app(Column(children: [
        BrandBand(brand,
            onMinimize: () => done.add('minimizou'),
            onClose: () => done.add('fechou')),
        Expanded(
            child: AbsorbPointer(
                child: guest(GuestStage.inside, brand: brand, hasBand: false))),
      ])));
      await t.tap(find.byTooltip('Minimizar'));
      await t.tap(find.byTooltip('Fechar'));
      expect(done, ['minimizou', 'fechou']);
    });

    test('marca estragada é o mesmo que não ter, e a cor sempre se lê', () {
      expect(CompanyBrand.fromJson(null), isNull);
      expect(CompanyBrand.fromJson({'name': 'X', 'color': 'azul'}), isNull);
      final bad = CompanyBrand.fromJson(
          {'name': 'X', 'color': '#f5b52e', 'logo': '???'})!;
      expect(bad.logo, isNull);
      expect(bad.onColor, const Color(0xFF13201D));
      expect(CompanyBrand.fromJson({'name': 'X', 'color': '#0024a8'})!.onColor,
          const Color(0xFFFFFFFF));
    });

    testWidgets('sem nome ainda é alguém', (t) async {
      size(t, 360, 600);
      await t.pumpWidget(app(guest(GuestStage.asking, name: ' ')));
      expect(find.text('Alguém quer entrar neste computador'), findsOneWidget);
    });

    test('o tempo como se fala', () {
      expect(spoken(const Duration(seconds: 40)), 'menos de 1 minuto');
      expect(spoken(const Duration(minutes: 18)), '18 min');
      expect(spoken(const Duration(hours: 2)), '2 h');
      expect(spoken(const Duration(hours: 1, minutes: 5)), '1 h 5 min');
    });
  });

  group('entrar por código', () {
    testWidgets('sem código, diz o que falta', (t) async {
      size(t, 760, 600);
      var entered = 0;
      await t.pumpWidget(app(code(onEnter: (_, __) => entered++)));
      await t.tap(find.text('Entrar').first);
      await t.pump();
      expect(
          find.text('Digite o código que a pessoa ditou.'), findsNWidgets(2));
      expect(entered, 0);
    });

    testWidgets('manda o código sem os espaços', (t) async {
      size(t, 760, 600);
      final log = <Object>[];
      final text = TextEditingController(text: '482 915 307');
      await t.pumpWidget(app(code(
          text: text,
          onEnter: (c, f) => log.add((c, f)),
          onAsk: (c) => log.add(c))));
      await t.tap(find.text('Entrar').first);
      await t.tap(find.text('Só arquivos'));
      await t.tap(find.text('Pedir para aceitarem lá'));
      expect(log, [('482915307', false), ('482915307', true), '482915307']);
    });

    testWidgets('recente sem nome mostra o código', (t) async {
      size(t, 760, 700);
      await t.pumpWidget(app(code()));
      expect(find.text('206524240'), findsOneWidget);
      expect(find.text('482915307 · Windows · ligado'), findsOneWidget);
    });

    testWidgets('janela estreita não estoura', (t) async {
      size(t, 420, 420);
      await t.pumpWidget(app(code()));
      expect(t.takeException(), isNull);
    });
  });

  testWidgets('arquivos: manda o que foi escolhido', (t) async {
    size(t, 900, 600);
    var sent = 0;
    await t.pumpWidget(app(files(onSend: () => sent++)));
    await t.tap(find.text('Mandar 2'));
    expect(sent, 1);
    expect(find.text('Mandando para RECEPÇÃO-02: Atualização NF-e 4.2.exe'),
        findsOneWidget);
    expect(find.text('Continuar'), findsOneWidget);
  });

  test('nome e data de arquivo como se lê', () {
    expect(fileName(r'C:\Usuários\Ana\Nota.pdf'), 'Nota.pdf');
    expect(fileName('/home/ana/pasta/'), 'pasta');
    expect(fileName('/'), '/');
    expect(fileDate(DateTime(2027, 1, 5, 9, 3)), '05/01/2027 09:03');
  });

  testWidgets('instalador', (t) async {
    size(t, 800, 600);
    var done = 0;
    await t.pumpWidget(app(install(onInstall: () => done++)));
    await t.ensureVisible(find.text('Instalar'));
    await t.tap(find.text('Instalar'));
    expect(done, 1);
  });

  test('todo botão do tema usa a nossa letra', () {
    for (final b in Brightness.values) {
      final t = aoLadoTheme(ThemeData(useMaterial3: false, brightness: b));
      for (final style in [
        t.elevatedButtonTheme.style,
        t.outlinedButtonTheme.style,
        t.textButtonTheme.style
      ]) {
        expect(style?.textStyle?.resolve({})?.fontFamily, 'Atkinson');
      }
    }
  });

  testWidgets('os passos da entrada', (t) async {
    String pt(String s) => s == 'Logging in...' ? 'Conferindo…' : s;
    expect(EnterStep.of('Connecting...', pt), EnterStep.find);
    expect(EnterStep.of('Conferindo…', pt), EnterStep.allow);
    expect(EnterStep.of('Waiting', pt), null);
    await t.pumpWidget(app(const EnterSteps(EnterStep.image)));
    expect(find.text('Computador encontrado'), findsOneWidget);
    expect(find.text('Entrada liberada'), findsOneWidget);
    expect(find.text('Recebendo a imagem'), findsOneWidget);
  });
}
