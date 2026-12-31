import 'dart:convert';
import 'dart:typed_data';

import 'package:flutter/material.dart';

import 'logo.dart';

/// A marca da empresa que cuida deste computador. Vem do registro daqui, nunca de quem entra.
class CompanyBrand {
  const CompanyBrand({required this.name, required this.color, this.logo});

  /// Resposta estragada é o mesmo que não ter marca: a janela abre com a do Ao Lado.
  static CompanyBrand? fromJson(dynamic json) {
    if (json is! Map || json['name'] is! String) return null;
    final color =
        int.tryParse('${json['color']}'.replaceFirst('#', ''), radix: 16);
    if (color == null) return null;
    Uint8List? logo;
    try {
      if (json['logo'] is String) logo = base64Decode(json['logo']);
    } on FormatException {
      logo = null;
    }
    return CompanyBrand(
        name: json['name'], color: Color(0xFF000000 | color), logo: logo);
  }

  final String name;
  final Color color;
  final Uint8List? logo;

  /// Branco ou preto, o que se lê melhor em cima da cor. A mesma conta do site.
  Color get onColor => color.computeLuminance() > .21
      ? const Color(0xFF13201D)
      : const Color(0xFFFFFFFF);
}

/// A logo num quadradinho branco: em cima da cor da empresa ela sumiria.
class CompanyLogo extends StatelessWidget {
  const CompanyLogo(this.brand, {super.key, this.size = 36});
  final CompanyBrand brand;
  final double size;

  @override
  Widget build(BuildContext context) {
    final logo = brand.logo;
    return Container(
      width: size,
      height: size,
      padding: EdgeInsets.all(size * .12),
      decoration: BoxDecoration(
          color: Colors.white, borderRadius: BorderRadius.circular(size * .22)),
      child: logo == null
          ? FittedBox(child: AoLadoLogo(size: size, mark: true))
          : Image.memory(logo,
              fit: BoxFit.contain,
              filterQuality: FilterQuality.medium,
              gaplessPlayback: true,
              errorBuilder: (_, __, ___) =>
                  FittedBox(child: AoLadoLogo(size: size, mark: true))),
    );
  }
}

/// A faixa do alto da janela. Com um atendimento só, ela é a barra de título.
class BrandBand extends StatelessWidget {
  const BrandBand(this.brand,
      {super.key, this.onDrag, this.onMinimize, this.onClose});
  final CompanyBrand brand;
  final VoidCallback? onDrag, onMinimize, onClose;

  @override
  Widget build(BuildContext context) {
    Widget button(String label, IconData icon, VoidCallback onTap) => Tooltip(
          message: label,
          child: InkWell(
            onTap: onTap,
            borderRadius: BorderRadius.circular(8),
            child: SizedBox(
                width: 36,
                height: 36,
                child: Icon(icon, size: 18, color: brand.onColor)),
          ),
        );
    return Material(
      color: brand.color,
      child: GestureDetector(
        behavior: HitTestBehavior.opaque,
        onPanStart: onDrag == null ? null : (_) => onDrag!(),
        child: Padding(
          padding: const EdgeInsets.fromLTRB(16, 10, 8, 10),
          child: Row(children: [
            CompanyLogo(brand),
            const SizedBox(width: 12),
            Expanded(
              child: Text(brand.name,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: TextStyle(
                      color: brand.onColor,
                      fontSize: 18,
                      fontWeight: FontWeight.w600)),
            ),
            if (onMinimize != null)
              button('Minimizar', Icons.remove, onMinimize!),
            if (onClose != null) button('Fechar', Icons.close, onClose!),
          ]),
        ),
      ),
    );
  }
}
