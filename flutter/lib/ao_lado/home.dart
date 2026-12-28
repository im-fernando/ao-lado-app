import 'package:flutter/material.dart';

import 'client.dart';
import 'computers_view.dart';
import 'login_view.dart';

/// Conta e computadores. O resto do app só precisa saber conectar.
class AoLadoHome extends StatefulWidget {
  const AoLadoHome(
      {super.key,
      required this.client,
      required this.onConnect,
      this.server = '',
      this.onServer});
  final AoLadoClient client;
  final Connect onConnect;
  final String server;
  final ValueChanged<String>? onServer;

  @override
  State<AoLadoHome> createState() => _AoLadoHomeState();
}

class _AoLadoHomeState extends State<AoLadoHome> {
  bool? _signedIn;
  String? _notice;
  late String _server = widget.server;

  @override
  void initState() {
    super.initState();
    _start();
  }

  Future<void> _start() async {
    try {
      final signedIn = await widget.client.signedIn();
      if (mounted) setState(() => _signedIn = signedIn);
    } on AoLadoError catch (e) {
      if (mounted) {
        setState(() {
          _signedIn = false;
          _notice = e.message;
        });
      }
    }
  }

  @override
  Widget build(BuildContext context) => switch (_signedIn) {
        null => const Center(child: CircularProgressIndicator()),
        true => ComputersView(
            client: widget.client,
            onConnect: widget.onConnect,
            onSignedOut: (notice) => setState(() {
              _signedIn = false;
              _notice = notice;
            }),
          ),
        false => LoginView(
            client: widget.client,
            server: _server,
            notice: _notice,
            onServer: (s) {
              _server = s;
              widget.onServer?.call(s);
            },
            onDone: () => setState(() {
              _signedIn = true;
              _notice = null;
            }),
          ),
      };
}
