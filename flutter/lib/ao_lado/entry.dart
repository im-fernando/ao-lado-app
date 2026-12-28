// O encaixe no RustDesk. Só este arquivo conhece os dois lados.

import 'dart:async';

import 'package:flutter/material.dart';
import 'package:url_launcher/url_launcher.dart';

import '../common.dart';
import '../models/platform_model.dart';
import 'client.dart';
import 'shell.dart';

const _serverOption = 'ao-lado-server';

class AoLadoWindow extends StatefulWidget {
  const AoLadoWindow(
      {super.key,
      required this.byCode,
      required this.notice,
      required this.onSettings});
  final Widget byCode, notice;
  final VoidCallback onSettings;

  @override
  State<AoLadoWindow> createState() => _AoLadoWindowState();
}

class _AoLadoWindowState extends State<AoLadoWindow> {
  final _client = AoLadoClient((r) => bind.aoLadoAsk(request: r));
  String? _server;

  @override
  void initState() {
    super.initState();
    unawaited(_findServer());
  }

  /// O último usado; sem ele, o que veio com o programa.
  Future<void> _findServer() async {
    var server = bind.mainGetLocalOption(key: _serverOption);
    if (server.isEmpty) {
      try {
        server = (await _client.here()).server;
      } on AoLadoError catch (e) {
        debugPrint('Ao Lado: $e');
      }
    }
    if (mounted) setState(() => _server = server);
  }

  @override
  Widget build(BuildContext context) {
    final server = _server;
    if (server == null) return const SizedBox();
    return AoLadoShell(
      client: _client,
      server: server,
      onServer: (s) => bind.mainSetLocalOption(key: _serverOption, value: s),
      onConnect: (engineId, {required name, required files}) async {
        // O nome dado pela equipe vai para a aba e para a moldura, no lugar do número.
        await bind.mainSetPeerAlias(id: engineId, alias: name);
        if (context.mounted) {
          connect(context, engineId, isFileTransfer: files);
        }
      },
      byCode: widget.byCode,
      code: gFFI.serverModel.serverId,
      password: gFFI.serverModel.serverPasswd,
      onNewPassword: () => bind.mainUpdateTemporaryPassword(),
      onSettings: widget.onSettings,
      onSite: (url) => launchUrl(Uri.parse(url)),
      notice: widget.notice,
    );
  }
}
