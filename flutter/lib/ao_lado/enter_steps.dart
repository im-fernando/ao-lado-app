import 'package:flutter/material.dart';

import 'colors.dart';

/// Em que ponto a entrada está. Enquanto espera, a pessoa vê o que já deu certo.
enum EnterStep {
  find('Connecting...'),
  allow('Logging in...'),
  image('Connected, waiting for image...');

  const EnterStep(this.key);

  /// O texto do RustDesk que marca este ponto.
  final String key;

  /// Há quem mande o texto cru e quem mande já traduzido.
  static EnterStep? of(String text, String Function(String) translate) => values
      .where((s) => text == s.key || text == translate(s.key))
      .firstOrNull;
}

class EnterSteps extends StatelessWidget {
  const EnterSteps(this.now, {super.key});
  final EnterStep now;

  static const _texts = [
    (
      'Computador encontrado',
      'Procurando o computador',
      'Está ligado e com internet'
    ),
    ('Entrada liberada', 'Conferindo a entrada', 'O acesso foi aceito'),
    ('Imagem chegou', 'Recebendo a imagem', 'Costuma levar até 5 segundos'),
  ];

  @override
  Widget build(BuildContext context) => Semantics(
        liveRegion: true,
        child: Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            for (final (i, step) in _texts.indexed)
              _row(AoLadoColors.of(context), i, step),
          ],
        ),
      );

  Widget _row(AoLadoColors c, int i, (String, String, String) step) {
    final done = i < now.index, going = i == now.index;
    return Padding(
      padding: const EdgeInsets.symmetric(vertical: 7),
      child: Row(children: [
        Container(
          width: 34,
          height: 34,
          alignment: Alignment.center,
          decoration: BoxDecoration(
              color: done
                  ? c.hereSoft
                  : going
                      ? AoLadoColors.there
                      : c.sunken,
              shape: BoxShape.circle),
          child: going
              ? const SizedBox(
                  width: 16,
                  height: 16,
                  child: CircularProgressIndicator(
                      strokeWidth: 2.5, color: AoLadoColors.onThere))
              : Icon(done ? Icons.check : Icons.more_horiz,
                  size: 18, color: done ? c.here : c.muted),
        ),
        const SizedBox(width: 12),
        Expanded(
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Text(done ? step.$1 : step.$2,
                  style: TextStyle(
                      color: done || going ? c.ink : c.muted,
                      fontSize: 15,
                      fontWeight: FontWeight.w600)),
              if (done || (going && now == EnterStep.image))
                Text(step.$3, style: TextStyle(color: c.muted, fontSize: 13)),
            ],
          ),
        ),
      ]),
    );
  }
}
