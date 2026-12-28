// A conversa da tela com o motor. Sem nada do RustDesk aqui, para dar para testar sozinho.

import 'dart:convert';

class AoLadoError implements Exception {
  AoLadoError(this.message, {this.signedOut = false});
  final String message;
  final bool signedOut;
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
  Computer(
      this.id, this.name, this.os, this.customer, this.state, this.options);
  final String id;
  final String name;
  final String? os;
  final String customer;
  final ComputerState state;
  final List<EntryOption> options;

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
      );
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
      throw AoLadoError(reply['error'], signedOut: reply['signedOut'] == true);
    }
    return reply['ok'];
  }

  Future<bool> signedIn() async => (await _call('state'))['signedIn'] == true;

  Future<void> login(String api, String email, String password) =>
      _call('login', {'api': api, 'email': email, 'password': password});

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
