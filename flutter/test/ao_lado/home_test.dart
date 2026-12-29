import 'dart:async';
import 'dart:convert';

import 'package:flutter/material.dart';
import 'package:flutter_hbb/ao_lado/client.dart';
import 'package:flutter_hbb/ao_lado/computers_view.dart';
import 'package:flutter_hbb/ao_lado/home.dart';
import 'package:flutter_test/flutter_test.dart';

Map<String, Object?> option(String id, String name, List<String> caps) => {
      'passwordId': id,
      'name': name,
      'role': 'FULL',
      'scope': 'TEAM',
      'capabilities': caps,
      'reservedService': false,
    };

Map<String, Object?> computer(String id, String name, String customer,
        {bool online = true,
        bool enrolled = true,
        List<Object> options = const []}) =>
    {
      'id': id,
      'name': name,
      'os': 'Windows 11',
      'customer': {'id': 'c', 'name': customer},
      'enrolled': enrolled,
      'online': online,
      'lastSeenAt': null,
      'entryOptions': options,
    };

final support =
    option('s1', 'Equipe', ['see', 'draw', 'control', 'send-files']);
final viewer = option('s2', 'Gerência', ['see', 'draw']);

/// O motor de mentira. Pedido que ninguém previu derruba o teste.
class Core {
  bool signedIn = true, twoFactor = false;
  List<Object> computers = [];
  Map<String, Object?>? enterReply, details, usage;
  bool canEnd = true;
  List<Map<String, Object?>> commands = [];
  Completer<void>? hold;
  bool registered = false, canRegister = true;
  Map<String, Object?> registerReply = {'ok': null};
  final asked = <Map<String, dynamic>>[];

  Future<String> ask(String request) async {
    final r = jsonDecode(request) as Map<String, dynamic>;
    asked.add(r);
    return jsonEncode(switch (r['do']) {
      'state' => {
          'ok': {'signedIn': signedIn}
        },
      'login' when twoFactor && r['code'] != '123456' => {
          'error': r['code'] == null ? 'Falta' : 'Código incorreto.',
          'signedOut': false,
          'codeNeeded': r['code'] == null,
        },
      'login' => r['password'] == 'certa'
          ? {'ok': null}
          : {'error': 'E-mail ou senha incorretos.', 'signedOut': false},
      'logout' => {'ok': null},
      'me' => {
          'ok': {
            'organizations': [
              {'id': 'o1', 'name': 'Prisma'}
            ]
          }
        },
      'computers' => {'ok': computers},
      'here' => {
          'ok': {
            'registered': registered,
            'canRegister': canRegister,
            'server': 'https://ao.test'
          }
        },
      'register' => _register(),
      'enter' => await _enter(),
      'details' => {
          'ok': {'details': details, 'reportedAt': null}
        },
      'usage' => {
          'ok': {'usage': usage, 'canEndPrograms': canEnd}
        },
      'end-program' || 'command' => {'ok': commands.removeAt(0)},
      _ => throw StateError('pedido não previsto: $r'),
    });
  }

  Map<String, Object?> _register() {
    registered = registerReply.containsKey('ok');
    return registerReply;
  }

  Future<Map<String, Object?>> _enter() async {
    await hold?.future;
    return enterReply ?? {'ok': '123456789'};
  }

  Iterable<Map<String, dynamic>> all(String what) =>
      asked.where((r) => r['do'] == what);
}

void main() {
  late Core core;
  late List<(String, bool)> connected;

  setUp(() {
    core = Core();
    connected = [];
  });

  Future<void> open(WidgetTester tester,
      {Size size = const Size(1000, 700)}) async {
    tester.view.physicalSize = size;
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(MaterialApp(
      home: Scaffold(
        body: AoLadoHome(
          client: AoLadoClient(core.ask),
          onConnect: (id, {required name, required files}) =>
              connected.add((id, files)),
        ),
      ),
    ));
    await tester.pumpAndSettle();
  }

  // Desmonta para o relógio que atualiza a lista não sobrar.
  Future<void> close(WidgetTester tester) =>
      tester.pumpWidget(const SizedBox());

  testWidgets('senha errada mostra o motivo, e a certa abre a lista',
      (tester) async {
    core.signedIn = false;
    core.computers = [computer('p1', 'RECEPÇÃO-02', 'Clínica Sorriso')];
    await open(tester);
    final fields = find.byType(TextField);
    await tester.enterText(fields.at(0), 'https://ao.test');
    await tester.enterText(fields.at(1), 'a@b.c');
    await tester.enterText(fields.at(2), 'errada');
    await tester.tap(find.text('Entrar'));
    await tester.pumpAndSettle();
    expect(find.text('E-mail ou senha incorretos.'), findsOneWidget);
    await tester.enterText(fields.at(2), 'certa');
    await tester.tap(find.text('Entrar'));
    await tester.pumpAndSettle();
    expect(find.text('RECEPÇÃO-02'), findsOneWidget);
    await close(tester);
  });

  testWidgets('conta com segundo fator pede o código sem perder a senha',
      (tester) async {
    core
      ..signedIn = false
      ..twoFactor = true
      ..computers = [computer('p1', 'RECEPÇÃO-02', 'Clínica')];
    await open(tester);
    final fields = find.byType(TextField);
    await tester.enterText(fields.at(0), 'https://ao.test');
    await tester.enterText(fields.at(1), 'a@b.c');
    await tester.enterText(fields.at(2), 'certa');
    expect(find.text('Código do aplicativo'), findsNothing);
    await tester.tap(find.text('Entrar'));
    await tester.pumpAndSettle();
    expect(find.text('Código do aplicativo'), findsOneWidget);
    expect(find.text('Falta'), findsNothing);
    await tester.enterText(fields.at(3), '999999');
    await tester.ensureVisible(find.text('Entrar'));
    await tester.tap(find.text('Entrar'));
    await tester.pumpAndSettle();
    expect(find.text('Código incorreto.'), findsOneWidget);
    await tester.enterText(fields.at(3), '123456');
    await tester.ensureVisible(find.text('Entrar'));
    await tester.tap(find.text('Entrar'));
    await tester.pumpAndSettle();
    expect(find.text('RECEPÇÃO-02'), findsOneWidget);
    expect(core.all('login').last['password'], 'certa');
    await close(tester);
  });

  testWidgets('entra com a senha que mais permite, sem digitar nada',
      (tester) async {
    core.computers = [
      computer('p1', 'RECEPÇÃO-02', 'Clínica', options: [viewer, support])
    ];
    await open(tester);
    await tester.tap(find.text('Entrar'));
    await tester.pumpAndSettle();
    expect(core.all('enter').single['passwordId'], 's1');
    expect(connected, [('123456789', false)]);
    await tester.tap(find.byIcon(Icons.folder_outlined));
    await tester.pumpAndSettle();
    expect(connected.last, ('123456789', true));
    await close(tester);
  });

  testWidgets('desligado ou sem registro não abre', (tester) async {
    core.computers = [
      computer('p1', 'A', 'X', online: false, options: [support]),
      computer('p2', 'B', 'X', enrolled: false),
    ];
    await open(tester);
    for (final button in find.text('Entrar').evaluate()) {
      await tester.tap(find.byWidget(button.widget), warnIfMissed: false);
    }
    await tester.pumpAndSettle();
    expect(core.all('enter'), isEmpty);
    expect(find.textContaining('Desligado'), findsOneWidget);
    expect(find.textContaining('Falta registrar'), findsOneWidget);
    await close(tester);
  });

  const gb = 1024 * 1024 * 1024;
  Map<String, Object?> program(String key, String name, num cpu, num memory,
          {bool own = false}) =>
      {
        'key': key,
        'name': name,
        'file': '$key.exe',
        'count': 1,
        'processor': cpu,
        'memoryBytes': memory * gb,
        'diskBytesPerSecond': 0,
        'protected': own,
      };
  void measuring() {
    core.computers = [
      computer('p1', 'RECEPÇÃO-02', 'Clínica', options: [support])
        ..['lowDisk'] = true
    ];
    core.details = {
      'system': 'Windows 11 Pro 24H2',
      'processor': 'Intel Core i5-10400',
      'cores': 6,
      'memoryBytes': 8 * gb,
      'graphics': null,
      'model': 'OptiPlex 3080',
      'hostname': 'RECEPCAO-02',
      'user': 'recepcao',
      'bootedAt': null,
      'addresses': ['192.168.0.34'],
      'appVersion': '29/12/2026',
      'disks': [
        {
          'name': 'C:',
          'label': '',
          'totalBytes': 238 * gb,
          'freeBytes': 14 * gb,
          'system': true
        }
      ],
    };
    core.usage = {
      'processor': 91,
      'memoryUsedBytes': 7 * gb,
      'memoryTotalBytes': 8 * gb,
      'diskBytesPerSecond': 0,
      'receivedBytesPerSecond': 2048,
      'sentBytesPerSecond': 0,
      'programs': [
        program('spotify', 'Spotify', 1, 3),
        program('chrome', 'Google Chrome', 38, 2),
        program('defender', 'Windows Defender', 27, 1, own: true),
      ],
    };
  }

  testWidgets('por dentro do computador: o que ele tem, e volta para a lista',
      (tester) async {
    measuring();
    await open(tester);
    expect(find.textContaining('disco quase cheio'), findsOneWidget);
    await tester.tap(find.text('RECEPÇÃO-02'));
    await tester.pumpAndSettle();
    expect(find.text('Intel Core i5-10400, 6 núcleos'), findsOneWidget);
    expect(find.textContaining('sobram 14 GB de 238 GB'), findsOneWidget);
    expect(find.text('94% usado'), findsOneWidget);
    expect(find.text('Placa de vídeo'), findsNothing);
    expect(core.all('usage'), isEmpty, reason: 'só mede com a aba aberta');
    await tester.tap(find.text('Entrar'));
    await tester.pumpAndSettle();
    expect(connected, [('123456789', false)]);
    await tester.tap(find.byTooltip('Voltar aos computadores'));
    await tester.pumpAndSettle();
    expect(find.text('Buscar'), findsOneWidget);
    await close(tester);
  });

  testWidgets('uso: o que pesa vem primeiro, e para de medir ao sair',
      (tester) async {
    measuring();
    await open(tester);
    await tester.tap(find.text('RECEPÇÃO-02'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Uso agora'));
    await tester.pumpAndSettle();
    double top(String name) => tester.getTopLeft(find.text(name)).dy;
    expect(find.text('Quase no limite'), findsOneWidget);
    expect(top('Google Chrome'), lessThan(top('Spotify')));
    await tester.tap(find.widgetWithText(TextButton, 'Memória'));
    await tester.pump();
    expect(top('Spotify'), lessThan(top('Google Chrome')));
    await tester.pump(const Duration(seconds: 2));
    await tester.pump();
    expect(core.all('usage').length, 2);

    // Minimizada, ninguém está olhando.
    for (final s in [AppLifecycleState.inactive, AppLifecycleState.hidden]) {
      tester.binding.handleAppLifecycleStateChanged(s);
    }
    await tester.pump(const Duration(seconds: 9));
    expect(core.all('usage').length, 2);
    for (final s in [AppLifecycleState.inactive, AppLifecycleState.resumed]) {
      tester.binding.handleAppLifecycleStateChanged(s);
    }
    await tester.pump();
    expect(core.all('usage').length, 3);

    await tester.tap(find.text('Resumo'));
    await tester.pumpAndSettle();
    await tester.pump(const Duration(seconds: 9));
    expect(core.all('usage').length, 3);
    await close(tester);
  });

  testWidgets('encerra só depois da resposta de lá, e mostra a recusa',
      (tester) async {
    measuring();
    core.commands = [
      {'id': 'o1', 'state': 'waiting', 'message': ''},
      {
        'id': 'o1',
        'state': 'failed',
        'message': 'O programa já tinha fechado.'
      },
      {'id': 'o2', 'state': 'done', 'message': ''},
    ];
    await open(tester);
    await tester.tap(find.text('RECEPÇÃO-02'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Uso agora'));
    await tester.pumpAndSettle();
    // O do sistema não tem botão.
    expect(find.text('Encerrar'), findsNWidgets(2));
    await tester.ensureVisible(find.text('Encerrar').first);
    await tester.pumpAndSettle();
    await tester.tap(find.text('Encerrar').first);
    await tester.pumpAndSettle();
    final confirm = find.descendant(
        of: find.byType(AlertDialog), matching: find.byType(FilledButton));
    await tester.tap(confirm);
    await tester.pump();
    expect(find.text('Encerrando…'), findsOneWidget);
    await tester.pump(const Duration(seconds: 1));
    await tester.pumpAndSettle();
    expect(find.text('O programa já tinha fechado.'), findsOneWidget);
    await tester.tap(confirm);
    await tester.pumpAndSettle();
    expect(find.byType(AlertDialog), findsNothing);
    expect(core.all('end-program').first['programKey'], 'chrome');
    expect(core.all('command').single['command'], 'o1');
    await close(tester);
  });

  testWidgets('no celular a tela de uso cabe', (tester) async {
    measuring();
    await open(tester, size: const Size(360, 740));
    await tester.tap(find.text('RECEPÇÃO-02'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Uso agora'));
    await tester.pumpAndSettle();
    await tester.scrollUntilVisible(find.text('Windows Defender'), 200,
        scrollable: find.byType(Scrollable).last);
    expect(find.text('38% · 2 GB'), findsOneWidget);
    expect(tester.takeException(), isNull);
    await close(tester);
  });

  testWidgets('clique duplo pede uma entrada só', (tester) async {
    core.computers = [
      computer('p1', 'A', 'X', options: [support])
    ];
    core.hold = Completer();
    await open(tester);
    await tester.tap(find.text('Entrar'));
    await tester.pump();
    await tester.tap(find.text('Abrindo…'), warnIfMissed: false);
    core.hold!.complete();
    await tester.pumpAndSettle();
    expect(core.all('enter').length, 1);
    await close(tester);
  });

  testWidgets('sem senha guardada, pede: errada fica na janela, certa entra',
      (tester) async {
    core.computers = [computer('p1', 'A', 'X')];
    core.enterReply = {'error': 'Senha incorreta.', 'signedOut': false};
    await open(tester);
    await tester.tap(find.text('Entrar'));
    await tester.pumpAndSettle();
    final dialog = find.byType(PasswordDialog);
    final secret =
        find.descendant(of: dialog, matching: find.byType(TextField));
    final submit = find.descendant(of: dialog, matching: find.text('Entrar'));
    await tester.enterText(secret, 'mesa-verde');
    await tester.tap(find.text('Guardar só para mim'));
    await tester.tap(submit);
    await tester.pumpAndSettle();
    expect(find.text('Senha incorreta.'), findsOneWidget);
    expect(connected, isEmpty);
    core.enterReply = null;
    await tester.tap(submit);
    await tester.pumpAndSettle();
    expect(dialog, findsNothing);
    expect(core.all('enter').last['save'], 'PRIVATE');
    expect(connected.length, 1);
    await close(tester);
  });

  testWidgets('sessão encerrada volta para a entrada dizendo por quê',
      (tester) async {
    core.computers = [
      computer('p1', 'A', 'X', options: [support])
    ];
    core.enterReply = {
      'error': 'Sua sessão terminou. Entre de novo.',
      'signedOut': true
    };
    await open(tester);
    await tester.tap(find.text('Entrar'));
    await tester.pumpAndSettle();
    expect(find.text('Entre na sua conta'), findsOneWidget);
    expect(find.text('Sua sessão terminou. Entre de novo.'), findsOneWidget);
  });

  testWidgets('cabe no celular sem estourar', (tester) async {
    core.computers = [
      computer('p1', 'COMPUTADOR-COM-NOME-BEM-COMPRIDO-DA-RECEPÇÃO', 'Clínica',
          options: [support, viewer])
    ];
    await open(tester, size: const Size(360, 700));
    expect(tester.takeException(), isNull);
    await tester.tap(find.byIcon(Icons.more_vert));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Abrir só os arquivos'));
    await tester.pumpAndSettle();
    expect(connected, [('123456789', true)]);
    await close(tester);
  });

  test('busca acha sem acento, pelo computador ou pelo cliente', () {
    final all = [
      for (final c in [
        computer('1', 'RECEPÇÃO', 'Clínica'),
        computer('2', 'CAIXA', 'Mercado'),
        computer('3', 'BALCÃO', 'Clínica'),
      ])
        Computer.fromJson(c)
    ];
    expect(groupByCustomer(all, 'recepcao').values.single.single.id, '1');
    expect(groupByCustomer(all, 'clinica').values.single.map((c) => c.id),
        ['3', '1']);
    expect(groupByCustomer(all, '').keys, ['Clínica', 'Mercado']);
  });
}
