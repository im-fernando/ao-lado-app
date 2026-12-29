// A conversa da tela com o motor. Sem nada do RustDesk aqui, para dar para testar sozinho.

import 'dart:convert';

class AoLadoError implements Exception {
  AoLadoError(this.message,
      {this.signedOut = false, this.codeNeeded = false});
  final String message;
  final bool signedOut;

  /// A senha está certa, e falta o código do aplicativo autenticador.
  final bool codeNeeded;
  @override
  String toString() => message;
}

class Organization {
  Organization(this.id, this.name);
  final String id;
  final String name;
}

/// Um jeito de entrar sem digitar: a senha guardada e o que ela dá a esta pessoa.
class EntryOption {
  EntryOption(this.passwordId, this.name, this.capabilities, this.reserved);
  final String passwordId;
  final String name;
  final Set<String> capabilities;
  final bool reserved;

  bool get seesScreen => capabilities.contains('see');
  bool get movesFiles =>
      capabilities.contains('send-files') ||
      capabilities.contains('take-files');

  /// O que a pessoa pode de fato, já limitado pelo papel dela. Igual ao site.
  String get role {
    if (capabilities.contains('manage-device')) return 'Acesso total';
    if (capabilities.contains('control')) return 'Suporte';
    return seesScreen ? 'Só ver' : 'Só arquivos';
  }
}

enum ComputerState { available, off, notEnrolled }

class Computer {
  Computer(this.id, this.name, this.os, this.customer, this.state, this.options,
      {this.lowDisk = false});
  final String id;
  final String name;
  final String? os;
  final String customer;
  final ComputerState state;
  final List<EntryOption> options;
  final bool lowDisk;

  factory Computer.fromJson(Map<String, dynamic> json) => Computer(
        json['id'],
        json['name'],
        json['os'],
        json['customer']['name'],
        json['enrolled'] != true
            ? ComputerState.notEnrolled
            : json['online'] == true
                ? ComputerState.available
                : ComputerState.off,
        [
          for (final o in json['entryOptions'])
            EntryOption(o['passwordId'], o['name'],
                Set<String>.from(o['capabilities']), o['reservedService'])
        ],
        // O servidor pode ser mais antigo que o app.
        lowDisk: json['lowDisk'] == true,
      );
}

class Disk {
  Disk(this.name, this.label, this.total, this.free, this.system);
  final String name, label;
  final num total, free;
  final bool system;

  double get used => total > 0 ? 1 - free / total : 0;

  /// A mesma conta do site.
  bool get almostFull => total > 0 && free / total < .1;
}

/// O que um computador contou de si. O que ele não soube dizer vem nulo.
class Details {
  Details.fromJson(Map<String, dynamic> json)
      : system = json['system'],
        processor = json['processor'],
        cores = json['cores'],
        memoryBytes = json['memoryBytes'],
        graphics = json['graphics'],
        model = json['model'],
        hostname = json['hostname'],
        user = json['user'],
        bootedAt = DateTime.tryParse(json['bootedAt'] ?? ''),
        addresses = List<String>.from(json['addresses']),
        appVersion = json['appVersion'],
        disks = [
          for (final d in json['disks'])
            Disk(d['name'], d['label'], d['totalBytes'], d['freeBytes'],
                d['system'])
        ];
  final String system, processor, hostname, appVersion;
  final int cores;
  final num memoryBytes;
  final String? graphics, model, user;
  final DateTime? bootedAt;
  final List<String> addresses;
  final List<Disk> disks;
}

class Program {
  Program.fromJson(Map<String, dynamic> json)
      : key = json['key'],
        name = json['name'],
        file = json['file'],
        count = json['count'],
        processor = json['processor'],
        memory = json['memoryBytes'],
        isProtected = json['protected'];
  final String key, name, file;
  final int count;
  final num processor, memory;

  /// Encerrar derrubaria o computador.
  final bool isProtected;
}

class Usage {
  Usage.fromJson(Map<String, dynamic> json)
      : processor = json['processor'],
        memoryUsed = json['memoryUsedBytes'],
        memoryTotal = json['memoryTotalBytes'],
        disk = json['diskBytesPerSecond'],
        received = json['receivedBytesPerSecond'],
        sent = json['sentBytesPerSecond'],
        programs = [for (final p in json['programs']) Program.fromJson(p)];
  final num processor, memoryUsed, memoryTotal, disk, received, sent;
  final List<Program> programs;
}

/// Este computador, do ponto de vista da equipe.
class Here {
  Here({required this.registered, required this.canRegister, this.server = ''});
  final bool registered;

  /// Só com o programa instalado, e por enquanto só no Windows.
  final bool canRegister;

  /// O servidor que veio com o programa.
  final String server;
}

class AoLadoClient {
  AoLadoClient(this._ask);
  final Future<String> Function(String request) _ask;

  Future<dynamic> _call(String what,
      [Map<String, Object?> args = const {}]) async {
    final reply = jsonDecode(await _ask(jsonEncode({'do': what, ...args})));
    if (reply['error'] != null) {
      throw AoLadoError(reply['error'],
          signedOut: reply['signedOut'] == true,
          codeNeeded: reply['codeNeeded'] == true);
    }
    return reply['ok'];
  }

  Future<bool> signedIn() async => (await _call('state'))['signedIn'] == true;

  /// `code` só depois de a conta pedir.
  Future<void> login(String api, String email, String password,
          {String? code}) =>
      _call('login', {
        'api': api,
        'email': email,
        'password': password,
        if (code != null) 'code': code,
      });

  Future<Here> here() async {
    final h = await _call('here');
    return Here(
        registered: h['registered'] == true,
        canRegister: h['canRegister'] == true,
        server: h['server'] ?? '');
  }

  /// O Windows pede permissão de administrador no meio.
  Future<void> register(String api, String code) =>
      _call('register', {'api': api, 'code': code});

  Future<void> logout() => _call('logout');

  Future<List<Organization>> organizations() async => [
        for (final o in (await _call('me'))['organizations'])
          Organization(o['id'], o['name'])
      ];

  Future<List<Computer>> computers(String organization) async => [
        for (final c
            in await _call('computers', {'organization': organization}))
          Computer.fromJson(c)
      ];

  /// Nulo: ele ainda não contou nada.
  Future<Details?> details(String organization, String computer) async {
    final reply = await _call(
        'details', {'organization': organization, 'computer': computer});
    return reply['details'] == null ? null : Details.fromJson(reply['details']);
  }

  /// O uso, e se esta pessoa pode encerrar programa.
  Future<(Usage?, bool)> usage(String organization, String computer) async {
    final reply = await _call(
        'usage', {'organization': organization, 'computer': computer});
    return (
      reply['usage'] == null ? null : Usage.fromJson(reply['usage']),
      reply['canEndPrograms'] == true
    );
  }

  /// Só volta depois de o computador responder.
  Future<void> endProgram(
      String organization, String computer, Program program) async {
    final where = {'organization': organization, 'computer': computer};
    var command = await _call('end-program',
        {...where, 'programKey': program.key, 'programName': program.name});
    while (command['state'] == 'waiting') {
      await Future.delayed(const Duration(seconds: 1));
      command = await _call('command', {...where, 'command': command['id']});
    }
    if (command['state'] == 'done') return;
    final message = command['message'] as String? ?? '';
    throw AoLadoError(message.isNotEmpty
        ? message
        : command['state'] == 'lost'
            ? 'O computador não respondeu. Confira se ele está ligado.'
            : 'Não deu para encerrar.');
  }

  /// Devolve o id que o motor usa para conectar.
  Future<String> enter(String organization, String computer,
          {String? passwordId, String? secret, String? save}) async =>
      await _call('enter', {
        'organization': organization,
        'computer': computer,
        if (passwordId != null) 'passwordId': passwordId,
        if (secret != null) 'secret': secret,
        if (save != null) 'save': save,
      });
}
