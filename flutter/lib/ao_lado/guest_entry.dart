// O encaixe da janela de quem recebe no RustDesk.

import 'dart:async';
import 'dart:convert';

import 'package:flutter/material.dart';
import 'package:get/get.dart';
import 'package:provider/provider.dart';
import 'package:window_manager/window_manager.dart';

import '../common.dart';
import '../common/widgets/audio_input.dart';
import '../consts.dart';
import '../desktop/pages/server_page.dart' show checkClickTime, closeByOperator;
import '../models/chat_model.dart';
import '../models/platform_model.dart';
import '../models/server_model.dart';
import '../models/state_model.dart';
import 'brand.dart';
import 'guest_view.dart';

/// Lida uma vez por janela: ela nasce a cada atendimento.
final Future<CompanyBrand?> _brand = () async {
  try {
    final reply = await bind.aoLadoAsk(request: jsonEncode({'do': 'brand'}));
    return CompanyBrand.fromJson(jsonDecode(reply)['ok']);
  } catch (e) {
    debugPrint('Ao Lado: sem a marca: $e');
    return null;
  }
}();

/// A faixa da marca no lugar da barra de título, quando há um atendimento só.
///
/// Fica por fora de `child`, que o RustDesk tranca quando quem mexe no mouse é quem entrou: lá dentro,
/// quem ajuda não conseguia nem tirar a janela da frente.
class GuestWindow extends StatefulWidget {
  const GuestWindow({super.key, required this.child});
  final Widget child;

  @override
  State<GuestWindow> createState() => _GuestWindowState();
}

class _GuestWindowState extends State<GuestWindow> {
  CompanyBrand? _company;

  @override
  void initState() {
    super.initState();
    _brand.then((brand) {
      if (mounted && brand != null) setState(() => _company = brand);
    });
  }

  /// O X de quem está sentado aqui encerra o acesso. O de quem entrou só tira a janela da frente:
  /// quem ajuda não quer cair no meio.
  Future<void> _shut(int id) async {
    final clicked = DateTime.now().millisecondsSinceEpoch;
    await bind.cmCheckClickTime(connId: id);
    Timer(const Duration(milliseconds: 120), () async {
      final fromHere = clicked - await bind.cmGetClickTime() > 120;
      if (fromHere) {
        closeByOperator();
      } else {
        await windowManager.minimize();
      }
    });
  }

  @override
  Widget build(BuildContext context) =>
      Consumer<ServerModel>(builder: (context, model, _) {
        final brand = _company;
        final alone = _isAlone(brand, model);
        return Column(children: [
          if (brand != null && alone)
            BrandBand(brand,
                onDrag: windowManager.startDragging,
                onMinimize: windowManager.minimize,
                onClose: () => _shut(model.clients.first.id)),
          // A mesma chave: a faixa que chega não recomeça a janela.
          Expanded(key: const ValueKey('guest'), child: widget.child),
        ]);
      });
}

bool _isAlone(CompanyBrand? brand, ServerModel model) =>
    brand != null && model.clients.length == 1;

class GuestPage extends StatefulWidget {
  const GuestPage({super.key, required this.client});
  final Client client;

  @override
  State<GuestPage> createState() => _GuestPageState();
}

class _GuestPageState extends State<GuestPage>
    with AutomaticKeepAliveClientMixin {
  /// O RustDesk não guarda esta: quem recebe começa deixando desenhar, que só aponta.
  bool _draw = true;
  CompanyBrand? _company;

  Client get _client => widget.client;

  @override
  bool get wantKeepAlive => true;

  @override
  void initState() {
    super.initState();
    _brand.then((brand) {
      if (mounted && brand != null) setState(() => _company = brand);
    });
    WidgetsBinding.instance.addPostFrameCallback((_) {
      gFFI.serverModel.tabController.onSelected?.call(_client.id.toString());
    });
  }

  /// Quem está controlando não pode clicar aqui por quem recebe: o RustDesk confere de quem foi.
  VoidCallback _mine(VoidCallback action) =>
      () => checkClickTime(_client.id, action);

  ValueChanged<bool>? _switch(String name, void Function(bool) save) {
    if (bind.mainGetBuildinOption(key: kOptionEnablePermChangeInAcceptWindow) ==
        'N') return null;
    return (on) {
      checkClickTime(_client.id, () {
        bind.cmSwitchPermission(connId: _client.id, name: name, enabled: on);
        if (mounted) setState(() => save(on));
      });
      // Se o clique não valeu, a chave volta para onde estava.
      Future.delayed(const Duration(milliseconds: 400), () {
        if (mounted) setState(() {});
      });
    };
  }

  GuestKind get _kind => switch (_client.type_()) {
        ClientType.remote => GuestKind.screen,
        ClientType.file => GuestKind.files,
        ClientType.camera => GuestKind.camera,
        ClientType.terminal => GuestKind.terminal,
        ClientType.portForward => GuestKind.tunnel,
      };

  List<GuestPermission> get _permissions {
    GuestPermission item(String label, IconData icon, String name, bool value,
            void Function(bool) save, {String? detail}) =>
        GuestPermission(label, icon,
            detail: detail, value: value, onChanged: _switch(name, save));
    final sound = item('Ouvir o som daqui', Icons.volume_up_outlined, 'audio',
        _client.audio, (v) => _client.audio = v);
    final record = item('Gravar', Icons.videocam_outlined, 'recording',
        _client.recording, (v) => _client.recording = v);
    if (_kind == GuestKind.camera) return [sound, record];
    if (_kind != GuestKind.screen || _client.disconnected) return [];
    return [
      item('Mexer no mouse e no teclado', Icons.near_me_outlined, 'keyboard',
          _client.keyboard, (v) => _client.keyboard = v,
          detail: 'Sem isto, só olha'),
      if (isWindows || isLinux)
        item('Desenhar na tela', Icons.draw_outlined, 'draw', _draw,
            (v) => _draw = v,
            detail: 'Só aponta onde clicar'),
      item('Copiar arquivos', Icons.folder_outlined, 'file', _client.file,
          (v) => _client.file = v,
          detail: 'Para cá e daqui'),
      item('Copiar e colar texto', Icons.content_copy, 'clipboard',
          _client.clipboard, (v) => _client.clipboard = v),
      sound,
      record,
      item('Reiniciar este computador', Icons.restart_alt, 'restart',
          _client.restart, (v) => _client.restart = v),
      if (isWindows)
        item('Bloquear o meu mouse e teclado', Icons.keyboard_outlined,
            'block_input', _client.blockInput, (v) => _client.blockInput = v),
      if (bind.mainSupportedPrivacyModeImpls() != '[]')
        item(
            'Esconder a minha tela',
            Icons.visibility_off_outlined,
            'privacy_mode',
            _client.privacyMode,
            (v) => _client.privacyMode = v),
    ];
  }

  void _accept({bool elevate = false}) {
    context.read<ServerModel>().sendLoginResponse(_client, true);
    if (elevate) _elevate();
    windowManager.minimize();
  }

  void _elevate() {
    context.read<ServerModel>().setShowElevation(false);
    bind.cmElevatePortable(connId: _client.id);
  }

  Future<void> _close() async {
    await bind.cmRemoveDisconnectedConnection(connId: _client.id);
    if (await bind.cmGetClientsLength() == 0) windowManager.close();
  }

  Future<void> _microphone() async {
    final info = await AudioInput.getDevicesInfo(true, true);
    final devices = info['devices'] as List<String>;
    if (!mounted) return;
    if (devices.isEmpty) {
      msgBox(gFFI.sessionId, 'custom-nocancel-info', 'Prompt',
          'no_audio_input_device_tip', '', gFFI.dialogManager);
      return;
    }
    final chosen = await showDialog<String>(
      context: context,
      builder: (context) => SimpleDialog(
        title: const Text('Microfone'),
        children: [
          for (final d in devices)
            RadioListTile<String>(
              value: d,
              groupValue: info['current'] as String,
              title: Text(d),
              onChanged: (v) => Navigator.pop(context, v),
            ),
        ],
      ),
    );
    if (chosen != null) AudioInput.setDevice(chosen, true, true);
  }

  List<GuestAction> _actions(ServerModel model, int unread) => [
        if (_kind == GuestKind.screen || _kind == GuestKind.camera)
          GuestAction(
              'Conversa',
              Icons.chat_bubble_outline,
              _mine(() => gFFI.chatModel
                  .toggleCMChatPage(MessageKey(_client.peerId, _client.id))),
              badge: unread),
        if (_kind == GuestKind.files)
          GuestAction('O que foi copiado', Icons.swap_horiz,
              _mine(() => gFFI.chatModel.toggleCMFilePage())),
        if (_client.incomingVoiceCall) ...[
          GuestAction(
              'Atender',
              Icons.call_outlined,
              _mine(() => bind.cmHandleIncomingVoiceCall(
                  id: _client.id, accept: true))),
          GuestAction(
              'Não atender',
              Icons.phone_disabled_outlined,
              _mine(() => bind.cmHandleIncomingVoiceCall(
                  id: _client.id, accept: false))),
        ],
        if (_client.inVoiceCall) ...[
          GuestAction('Microfone', Icons.mic_none, _mine(_microphone)),
          GuestAction('Desligar a chamada', Icons.call_end,
              _mine(() => bind.cmCloseVoiceCall(id: _client.id))),
        ],
        if (_client.fromSwitch)
          GuestAction('Trocar de lado', Icons.swap_horiz,
              _mine(() => bind.cmSwitchBack(connId: _client.id))),
        if (_kind == GuestKind.screen &&
            model.showElevation &&
            bind.cmCanElevate())
          GuestAction('Liberar como administrador', Icons.shield_outlined,
              _mine(() {
            _elevate();
            windowManager.minimize();
          })),
      ];

  /// Com um atendimento só, a faixa da marca é a barra de título. Com mais, as abas voltam.
  void _placeTabs(bool alone) {
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (stateGlobal.showTabBar.value == alone) {
        stateGlobal.showTabBar.value = !alone;
      }
    });
  }

  @override
  Widget build(BuildContext context) {
    super.build(context);
    return Consumer<ServerModel>(builder: (context, model, _) {
      final alone = _isAlone(_company, model);
      _placeTabs(alone);
      return Obx(() => GuestCard(
            brand: _company,
            hasBand: !alone,
            name: _client.name,
            code: _client.peerId,
            kind: _kind,
            stage: _client.disconnected
                ? GuestStage.gone
                : _client.authorized
                    ? GuestStage.inside
                    : GuestStage.asking,
            permissions: _permissions,
            actions: _actions(model, _client.unreadChatMessageCount.value),
            waitsPassword: model.approveMode == 'password',
            onAccept: _mine(_accept),
            onRefuse: _mine(() => bind.cmCloseConnection(connId: _client.id)),
            onRemove: _mine(() => bind.cmCloseConnection(connId: _client.id)),
            onClose: _mine(_close),
          ));
    });
  }
}
