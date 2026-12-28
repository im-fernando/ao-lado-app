import 'package:flutter/material.dart';

import 'colors.dart';
import 'logo.dart';
import 'session_panels.dart';
import 'widgets.dart';

/// O instalador do Windows.
class InstallView extends StatelessWidget {
  const InstallView({
    super.key,
    required this.path,
    required this.warning,
    required this.options,
    required this.ready,
    required this.busy,
    required this.onPath,
    required this.onLicense,
    required this.onCancel,
    required this.onInstall,
    this.onRun,
  });
  final TextEditingController path;
  final Widget warning;
  final List<(String, bool, ValueChanged<bool>)> options;
  final bool ready, busy;
  final VoidCallback onPath, onLicense, onInstall;
  final VoidCallback? onCancel, onRun;

  @override
  Widget build(BuildContext context) {
    final c = AoLadoColors.of(context);
    return Material(
      color: c.app,
      child: Center(
        child: SingleChildScrollView(
          padding: const EdgeInsets.all(20),
          child: Container(
            constraints: const BoxConstraints(maxWidth: 560),
            padding: const EdgeInsets.all(28),
            decoration: BoxDecoration(
              color: c.surface,
              border: Border.all(color: c.line),
              borderRadius: BorderRadius.circular(16),
            ),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                const Align(
                    alignment: Alignment.centerLeft, child: AoLadoLogo()),
                const SizedBox(height: 18),
                Text('Instalar neste computador',
                    style: TextStyle(
                        color: c.ink,
                        fontSize: 24,
                        fontWeight: FontWeight.w700)),
                const SizedBox(height: 4),
                Text(
                    'Instalado, dá para receber ajuda com a janela fechada e nas telas de administrador.',
                    style: TextStyle(color: c.muted)),
                const SizedBox(height: 18),
                Text('Pasta',
                    style:
                        TextStyle(color: c.ink, fontWeight: FontWeight.w600)),
                const SizedBox(height: 6),
                Row(children: [
                  Expanded(child: TextField(controller: path, readOnly: true)),
                  const SizedBox(width: 10),
                  SecondaryButton('Trocar', onPressed: ready ? onPath : null),
                ]),
                warning,
                const SizedBox(height: 10),
                for (final (label, value, change) in options)
                  SwitchRow(label,
                      value: value, onChanged: ready ? change : null),
                const SizedBox(height: 8),
                Wrap(
                  crossAxisAlignment: WrapCrossAlignment.center,
                  children: [
                    Text('Ao instalar, você aceita a',
                        style: TextStyle(color: c.muted, fontSize: 13)),
                    TextButton(
                        onPressed: onLicense,
                        child: const Text('licença AGPL-3.0',
                            style: TextStyle(fontSize: 13))),
                  ],
                ),
                const SizedBox(height: 10),
                if (busy) ...[
                  const LinearProgressIndicator(),
                  const SizedBox(height: 14),
                ],
                Wrap(
                  alignment: WrapAlignment.end,
                  spacing: 10,
                  runSpacing: 10,
                  children: [
                    SecondaryButton('Cancelar', onPressed: onCancel),
                    if (onRun != null)
                      SecondaryButton('Usar sem instalar',
                          onPressed: ready ? onRun : null),
                    PrimaryButton(busy ? 'Instalando…' : 'Instalar',
                        busy: !ready, onPressed: onInstall),
                  ],
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}
