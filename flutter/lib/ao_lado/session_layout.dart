import 'package:flutter/foundation.dart';

// Quanto a moldura do acesso ocupa em volta da imagem. O motor desconta isto da janela para saber o
// tamanho da imagem e onde o mouse está: mudou aqui, muda lá sozinho (`CanvasModel`).

const double kSessionBarHeight = 76;
const double kSessionEdge = 3;

/// O nome do computador, preso por fora da moldura para não tapar o alto da tela de lá.
const double kSessionLabelHeight = 26;
const double kSessionRailWidth = 76;

/// As ferramentas de desenho estão abertas dos dois lados da imagem. Um por janela: só a aba da
/// frente desenha.
final sessionRails = ValueNotifier(false);
