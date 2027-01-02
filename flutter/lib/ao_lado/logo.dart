import 'package:flutter/material.dart';

import 'colors.dart';

/// Dois lados, um ao lado do outro: o verde é este, o amarelo é o outro.
class AoLadoLogo extends StatelessWidget {
  const AoLadoLogo({super.key, this.size = 28, this.mark = false});
  final double size;

  /// Só o símbolo, onde o nome não cabe.
  final bool mark;

  @override
  Widget build(BuildContext context) {
    final c = AoLadoColors.of(context);
    final unit = size / 40;
    Widget side(double left, double top, Color color) => Positioned(
          left: left * unit,
          top: top * unit,
          child: Container(
            width: 18 * unit,
            height: 24 * unit,
            decoration: BoxDecoration(
                color: color, borderRadius: BorderRadius.circular(3 * unit)),
          ),
        );
    return Row(mainAxisSize: MainAxisSize.min, children: [
      SizedBox(
        width: size,
        height: size,
        child: Stack(children: [
          side(2, 12, c.here),
          side(20, 4, AoLadoColors.there),
        ]),
      ),
      if (!mark) ...[
        const SizedBox(width: 8),
        Text('Ao Lado',
            style: TextStyle(
                color: c.ink, fontSize: 18, fontWeight: FontWeight.w600)),
      ],
    ]);
  }
}
