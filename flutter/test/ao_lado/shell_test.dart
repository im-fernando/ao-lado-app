import 'package:flutter/material.dart';
import 'package:flutter_hbb/ao_lado/client.dart';
import 'package:flutter_hbb/ao_lado/shell.dart';
import 'package:flutter_test/flutter_test.dart';

import 'home_test.dart' show Core, computer, support;

Widget shell(Core core,
        {ValueChanged<String>? onSite,
        VoidCallback? onNewPassword,
        VoidCallback? onSettings,
        Widget? notice,
        String server = 'https://ao.test'}) =>
    AoLadoShell(
      client: AoLadoClient(core.ask),
      server: server,
      onServer: (_) {},
      onConnect: (_, {required name, required files}) {},
      byCode: const Text('tela do código'),
      code: TextEditingController(text: '446 440 492'),
      password: TextEditingController(text: 'k7m2xp'),
      onNewPassword: onNewPassword ?? () {},
      settings: (_) => const Text("ajustes"),
      onSite: onSite ?? (_) {},
      notice: notice,
    );

void main() {
  late Core core;
  setUp(() => core = Core()
    ..computers = [
      computer('p1', 'RECEPÇÃO-02', 'Clínica', options: [support])
    ]);

  Future<void> open(WidgetTester tester, Widget child) async {
    tester.view.physicalSize = const Size(800, 600);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(MaterialApp(home: Scaffold(body: child)));
    await tester.pumpAndSettle();
  }

  Future<void> goHere(WidgetTester tester) async {
    await tester.tap(find.text('Este computador').first);
    await tester.pumpAndSettle();
  }

  testWidgets('abre nos computadores e troca de página', (tester) async {
    await open(tester, shell(core));
    expect(find.text('RECEPÇÃO-02').hitTestable(), findsOneWidget);
    await tester.tap(find.text('Entrar por código'));
    await tester.pumpAndSettle();
    expect(find.text('tela do código').hitTestable(), findsOneWidget);
    expect(find.text('RECEPÇÃO-02').hitTestable(), findsNothing);
    await tester.pumpWidget(const SizedBox());
  });

  testWidgets('mostra o código e troca a senha avulsa', (tester) async {
    var changed = 0;
    await open(tester, shell(core, onNewPassword: () => changed++));
    await goHere(tester);
    for (final part in ['446', '440', '492', 'k7m2xp']) {
      expect(find.text(part).hitTestable(), findsOneWidget);
    }
    await tester.tap(find.text('Trocar a senha'));
    expect(changed, 1);
    await tester.pumpWidget(const SizedBox());
  });

  testWidgets('coloca na equipe: o erro aparece, e dando certo o código some',
      (tester) async {
    core.registerReply = {
      'error': 'Código inválido ou vencido. Gere outro no site.',
      'signedOut': false
    };
    await open(tester, shell(core));
    await goHere(tester);
    final button = find.widgetWithText(FilledButton, 'Colocar na equipe');
    await tester.tap(button);
    await tester.pumpAndSettle();
    expect(core.all('register'), isEmpty);
    final code = find.descendant(
        of: find.ancestor(of: button, matching: find.byType(Row)).first,
        matching: find.byType(TextField));
    await tester.enterText(code, 'ABCD-1234');
    await tester.tap(button);
    await tester.pumpAndSettle();
    expect(find.textContaining('inválido ou vencido'), findsOneWidget);
    core.registerReply = {'ok': null};
    await tester.tap(button);
    await tester.pumpAndSettle();
    expect(core.all('register').last['api'], 'https://ao.test');
    expect(find.text('Faz parte da equipe').hitTestable(), findsOneWidget);
    expect(find.text('446'), findsNothing);
    await tester.pumpWidget(const SizedBox());
  });

  testWidgets('sem instalar, explica em vez de mostrar um campo que falharia',
      (tester) async {
    core.canRegister = false;
    await open(tester, shell(core));
    await goHere(tester);
    expect(find.textContaining('Instale o programa'), findsOneWidget);
    expect(
        find.widgetWithText(FilledButton, 'Colocar na equipe'), findsNothing);
    await tester.pumpWidget(const SizedBox());
  });

  testWidgets('equipe e histórico abrem o site', (tester) async {
    final opened = <String>[];
    await open(tester, shell(core, onSite: opened.add));
    await tester.tap(find.text('Equipe e histórico'));
    expect(opened, ['https://ao.test']);
    await tester.pumpWidget(const SizedBox());
  });
}
