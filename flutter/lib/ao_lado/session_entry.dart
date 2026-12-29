// O encaixe da tela do acesso no RustDesk: o que cada botão faz de verdade.

import 'dart:async';
import 'dart:convert';

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:get/get.dart';

import '../common.dart';
import '../common/shared_state.dart';
import '../common/widgets/dialog.dart';
import '../common/widgets/toolbar.dart';
import '../consts.dart';
import '../desktop/pages/remote_page.dart';
import '../desktop/widgets/tabbar_widget.dart';
import '../models/chat_model.dart';
import '../models/model.dart';
import '../models/platform_model.dart';
import '../models/state_model.dart';
import 'colors.dart';
import 'marks.dart';
import 'marks_view.dart';
import 'session_frame.dart';
import 'session_layout.dart';
import 'session_panels.dart';

class SessionWindow extends StatefulWidget {
  const SessionWindow(
      {super.key,
      required this.id,
      required this.ffi,
      required this.tabs,
      required this.child});
  final String id;
  final FFI ffi;
  final DesktopTabController? tabs;
  final Widget child;

  @override
  State<SessionWindow> createState() => _SessionWindowState();
}

class _SessionWindowState extends State<SessionWindow> {
  late final MarksController _marks;
  StreamSubscription? _tabChange;

  String get id => widget.id;
  FFI get ffi => widget.ffi;

  SessionID get _session => ffi.sessionId;
  FfiModel get _model => ffi.ffiModel;
  PeerInfo get _peer => _model.pi;

  bool _option(String name) =>
      bind.sessionGetToggleOptionSync(sessionId: _session, arg: name);
  Future<void> _toggle(String name) =>
      bind.sessionToggleOption(sessionId: _session, value: name);
  bool _allowed(String permission) => _model.permissions[permission] != false;

  @override
  void initState() {
    super.initState();
    _marks = MarksController(
        (order) => bind.sessionDrawMark(sessionId: _session, command: order));
    _marks.addListener(_syncRails);
    sessionRails.addListener(_resize);
    _tabChange = widget.tabs?.state.listen((state) {
      final front = state.selected >= 0 && state.selected < state.tabs.length
          ? state.tabs[state.selected].key
          : null;
      if (front != id) _marks.stop();
    });
  }

  @override
  void dispose() {
    _tabChange?.cancel();
    sessionRails.removeListener(_resize);
    if (_marks.active) sessionRails.value = false;
    _marks.dispose();
    super.dispose();
  }

  bool _railsOpen = false;
  void _syncRails() {
    if (_railsOpen == _marks.active) return;
    _railsOpen = _marks.active;
    sessionRails.value = _railsOpen;
    // Solta o teclado de lá. Ele volta quando o mouse entrar na imagem de novo.
    if (_railsOpen) {
      ffi.inputModel.enterOrLeave(false);
      // A conversa abre por cima das ferramentas.
      ffi.chatModel.hideChatWindowOverlay();
    }
  }

  void _resize() => ffi.canvasModel.updateViewStyle();

  MarksGeometry? _geometry() {
    final rect = _model.rect;
    final canvas = ffi.canvasModel;
    if (rect == null || canvas.scale <= 0) return null;
    return marksGeometry(
      remote: rect,
      scale: canvas.scale,
      window: canvas.size,
      scrolled: canvas.scrollStyle == ScrollStyle.scrollauto
          ? null
          : Offset(canvas.scrollX, canvas.scrollY),
      moved: Offset(canvas.x, canvas.y),
    );
  }

  bool get _canMark =>
      _peer.platformAdditions[kMarksSupport] == true && _peer.isSet.isTrue;

  @override
  Widget build(BuildContext context) => ListenableBuilder(
        listenable: Listenable.merge([_model, ffi.recordingModel, _marks]),
        builder: (context, _) => Obx(() {
          final name = DesktopTab.tablabelGetter(id).value;
          final hidden = PrivacyModeState.find(id).value.isNotEmpty;
          final monitors = _peer.displaysCount.value;
          final unread = UnreadChatCountState.find(id).value;
          if (_peer.isSet.isFalse) {
            return SessionFrame(
              title: 'Entrando em $name',
              titleStays: true,
              fullscreen: stateGlobal.fullscreen.value,
              onExitFullscreen: () => stateGlobal.setFullscreen(false),
              actions: [
                SessionAction('Cancelar', Icons.close,
                    danger: true, onTap: () => closeConnection(id: id)),
              ],
              child: Stack(children: [Positioned.fill(child: widget.child)]),
            );
          }
          return SessionFrame(
            title: _marks.active
                ? 'Desenhando em $name. Esc volta para o mouse'
                : hidden
                    ? '$name: tela de lá escondida'
                    : _model.viewOnly || !_model.keyboard
                        ? 'Só vendo $name'
                        : 'Você está em $name',
            titleStays:
                _marks.active || hidden || _model.viewOnly || !_model.keyboard,
            fullscreen: stateGlobal.fullscreen.value,
            onExitFullscreen: () => stateGlobal.setFullscreen(false),
            left: _marks.active ? MarksToolRail(_marks) : null,
            right: _marks.active
                ? MarksOptionsRail(_marks, onPhoto: _photo(context))
                : null,
            actions: [
              _control(),
              _markAction(),
              if (_model.keyboard)
                SessionAction('Teclado', Icons.keyboard_outlined,
                    panel: _keyboardPanel),
              if (_allowed('file'))
                SessionAction('Arquivos', Icons.folder_outlined,
                    onTap: () => connect(context, id, isFileTransfer: true)),
              SessionAction('Conversa', Icons.chat_bubble_outline,
                  badge: unread, panel: _chatPanel),
              if (monitors > 1)
                SessionAction('Telas ($monitors)', Icons.monitor,
                    panel: _monitorsPanel),
              SessionAction('Tamanho', Icons.zoom_in, panel: _sizePanel),
              if (!stateGlobal.fullscreen.value)
                SessionAction('Tela cheia', Icons.fullscreen,
                    onTap: () => stateGlobal.setFullscreen(true)),
              SessionAction('Mais', Icons.more_horiz, panel: _morePanel),
              SessionAction('Encerrar', Icons.close,
                  danger: true, onTap: _close),
            ],
            // A imagem fica sempre na mesma posição da árvore.
            child: Stack(children: [
              Positioned.fill(child: widget.child),
              if (_marks.active)
                Positioned.fill(
                  child: MarksLayer(
                      marks: _marks,
                      geometry: _geometry,
                      canvas: ffi.canvasModel),
                ),
            ]),
          );
        }),
      );

  SessionAction _markAction() => SessionAction(
        'Marcar',
        Icons.draw_outlined,
        active: _marks.active,
        onTap: () => _marks.active ? _marks.stop() : _marks.start(),
        panel: _canMark
            ? null
            : (_) => const SessionPanel(title: 'Marcar', children: [
                  Text('Este computador não mostra desenhos. Se o Ao Lado de '
                      'lá é antigo, atualize e entre de novo.'),
                ]),
      );

  VoidCallback? _photo(BuildContext context) =>
      toolbarControls(context, id, ffi)
          .where((c) => c.actionId == kShortcutActionScreenshot)
          .firstOrNull
          ?.onPressed;

  SessionAction _control() {
    final canControl = _model.keyboard;
    final controlling = canControl && !_model.viewOnly;
    return SessionAction(
      canControl ? 'Controlar' : 'Só ver',
      canControl ? Icons.near_me_outlined : Icons.visibility_outlined,
      active: !_marks.active && (controlling || !canControl),
      onTap: _marks.active
          ? _marks.stop
          : canControl
              ? _switchControl
              : null,
    );
  }

  Future<void> _switchControl() async {
    final wanted = !_model.viewOnly;
    await _toggle(kOptionToggleViewOnly);
    final now = await bind.sessionGetToggleOption(
        sessionId: _session, arg: kOptionToggleViewOnly);
    _model.setViewOnly(id, now ?? wanted);
  }

  Future<void> _close() async {
    if (await showConnEndAuditDialogCloseCanceled(ffi: ffi)) return;
    closeConnection(id: id);
  }

  Widget _keyboardPanel(BuildContext context) {
    final active = !_model.viewOnly;
    return SessionPanel(title: 'Teclado', children: [
      if (_peer.platform == kPeerPlatformLinux || _peer.sasEnabled)
        ActionRow('Ctrl + Alt + Del',
            icon: Icons.keyboard_command_key,
            onTap: active
                ? () => bind.sessionCtrlAltDel(sessionId: _session)
                : null),
      ActionRow('Bloquear a tela de lá',
          icon: Icons.lock_outline,
          onTap: active
              ? () => bind.sessionLockScreen(sessionId: _session)
              : null),
      ActionRow('Colar digitando',
          icon: Icons.content_paste,
          detail: 'Para campos que não aceitam colar',
          onTap: active ? _typeClipboard : null),
      ActionRow('Digitar a senha do sistema',
          icon: Icons.password,
          detail: 'Guarda a senha do Windows deste computador',
          onTap: active
              ? () => handleOsPasswordAction(_session, ffi.dialogManager)
              : null),
      const PanelHeading('Alguma tecla sai errada?'),
      ChoiceGroup<String>(
        load: () => bind.sessionGetKeyboardMode(sessionId: _session),
        save: (mode) async {
          await bind.sessionSetKeyboardMode(sessionId: _session, value: mode);
          await ffi.inputModel.updateKeyboardMode();
        },
        options: [
          for (final (mode, label, detail) in const [
            (kKeyMapMode, 'Pela posição', 'Vale o desenho do teclado de lá'),
            (kKeyTranslateMode, 'Pela letra', 'Sai o que está na sua tecla'),
            (kKeyLegacyMode, 'Compatível', 'Para sistemas antigos'),
          ])
            if (bind.sessionIsKeyboardModeSupported(
                sessionId: _session, mode: mode))
              (mode, label, detail),
        ],
      ),
      for (final t in toolbarKeyboardToggles(ffi))
        SwitchRow(_text(t.child),
            value: t.value,
            onChanged: t.onChanged == null ? null : (v) => t.onChanged!(v)),
    ]);
  }

  Future<void> _typeClipboard() async {
    final text = (await Clipboard.getData(Clipboard.kTextPlain))?.text;
    if (text != null && text.isNotEmpty) {
      bind.sessionInputString(sessionId: _session, value: text);
    }
  }

  Widget _chatPanel(BuildContext context) =>
      SessionPanel(title: 'Conversa', children: [
        ActionRow('Escrever', icon: Icons.chat_bubble_outline, onTap: () {
          ffi.chatModel
              .changeCurrentKey(MessageKey(id, ChatModel.clientModeID));
          ffi.chatModel.toggleChatOverlay();
          UnreadChatCountState.find(id).value = 0;
        }),
        Obx(() => switch (ffi.chatModel.voiceCallStatus.value) {
              VoiceCallStatus.connected ||
              VoiceCallStatus.waitingForResponse =>
                ActionRow('Desligar a chamada',
                    icon: Icons.call_end,
                    onTap: () =>
                        bind.sessionCloseVoiceCall(sessionId: _session)),
              _ => ActionRow('Falar por voz',
                  icon: Icons.mic_none,
                  detail: 'Quem está lá precisa aceitar',
                  onTap: () =>
                      bind.sessionRequestVoiceCall(sessionId: _session)),
            }),
      ]);

  Widget _monitorsPanel(BuildContext context) => Obx(() {
        final current = CurrentDisplayState.find(id).value;
        final privacy = PrivacyModeState.find(id).value;
        final canSwitch =
            privacy.isEmpty || allowDisplaySwitchInPrivacyMode(_peer, privacy);
        final windows =
            bind.sessionGetDisplaysAsIndividualWindows(sessionId: _session) ==
                'Y';
        void open(int i) {
          if (i == current || !canSwitch) return;
          if (windows && _peer.isSupportMultiDisplay) {
            openMonitorInNewTabOrWindow(i, id, _peer);
          } else {
            openMonitorInTheSameTab(i, ffi, _peer);
          }
        }

        return SessionPanel(
          title: 'Monitores de lá',
          subtitle: canSwitch
              ? 'Na mesma posição em que estão na mesa'
              : 'Mostre a tela de lá para trocar de monitor',
          children: [
            MonitorMap(
              monitors: [
                for (final d in _peer.displays)
                  Rect.fromLTWH(d.x, d.y, d.width / d.scale, d.height / d.scale)
              ],
              current: current == kAllDisplayValue ? null : current,
              onTap: open,
            ),
            const SizedBox(height: 12),
            if (_peer.isSupportMultiDisplay) ...[
              ChoiceRow('Um de cada vez',
                  selected: current != kAllDisplayValue, onTap: () => open(0)),
              ChoiceRow('Todos nesta janela',
                  selected: current == kAllDisplayValue,
                  onTap: () => open(kAllDisplayValue)),
              SwitchRow('Abrir cada um na própria janela',
                  value: windows,
                  onChanged: (v) => bind.sessionSetDisplaysAsIndividualWindows(
                      sessionId: _session, value: v ? 'Y' : 'N')),
            ],
            _Later(
              load: () => toolbarCursor(context, id, ffi),
              only: const {'follow_remote_cursor'},
            ),
          ],
        );
      });

  Widget _sizePanel(BuildContext context) =>
      SessionPanel(title: 'Tamanho e imagem', children: [
        ChoiceGroup<String>(
          load: () => bind.sessionGetViewStyle(sessionId: _session),
          save: (v) async {
            await bind.sessionSetViewStyle(sessionId: _session, value: v);
            ffi.canvasModel.updateViewStyle();
          },
          options: const [
            (kRemoteViewStyleAdaptive, 'Caber na janela', null),
            (
              kRemoteViewStyleOriginal,
              'Tamanho real',
              'Sem reduzir: role para ver o resto'
            ),
          ],
        ),
        ..._resolution(),
        const PanelHeading('O que importa mais'),
        ChoiceGroup<String>(
          load: () => bind.sessionGetImageQuality(sessionId: _session),
          save: (v) =>
              bind.sessionSetImageQuality(sessionId: _session, value: v),
          options: const [
            (kRemoteImageQualityBest, 'Nitidez', 'Letra miúda e desenho'),
            (kRemoteImageQualityBalanced, 'Equilíbrio', null),
            (kRemoteImageQualityLow, 'Rapidez', 'Para internet fraca'),
          ],
        ),
      ]);

  /// Muda a resolução do monitor DE LÁ, e por isso diz o que vai fazer.
  List<Widget> _resolution() {
    final display = _peer.tryGetDisplayIfNotAllDisplay();
    if (!_model.keyboard || _model.viewOnly || display == null) return [];
    final here = _myMonitor();
    final best = here == null
        ? null
        : bestResolution(
            [for (final r in _peer.resolutions) (r.width, r.height)],
            here.$1,
            here.$2);
    final now = (display.width, display.height);
    void change((int, int) r) => bind.sessionChangeResolution(
        sessionId: _session,
        display: _peer.currentDisplay,
        width: r.$1,
        height: r.$2);
    return [
      if (best != null && best != now)
        ActionRow('Ajustar o monitor de lá ao meu',
            icon: Icons.fit_screen_outlined,
            detail:
                'Muda de ${now.$1}×${now.$2} para ${best.$1}×${best.$2} até você sair',
            onTap: () => change(best)),
      if (_model.isOriginalResolutionSet && !_model.isOriginalResolution)
        ActionRow('Voltar à resolução de lá',
            icon: Icons.undo,
            detail: '${display.originalWidth}×${display.originalHeight}',
            onTap: () =>
                change((display.originalWidth, display.originalHeight))),
    ];
  }

  (int, int)? _myMonitor() {
    try {
      final d = json.decode(bind.mainGetMainDisplay());
      return (d['w'] as int, d['h'] as int);
    } catch (e) {
      debugPrint('Ao Lado: sem a resolução deste monitor: $e');
      return null;
    }
  }

  Widget _morePanel(BuildContext context) {
    final controls = {
      for (final c in toolbarControls(context, id, ffi))
        if (c.actionId != null) c.actionId!: c.onPressed
    };
    final canBlock = _model.keyboard &&
        _allowed('block_input') &&
        _peer.platform == kPeerPlatformWindows;
    return SessionPanel(title: 'Privacidade', children: [
      if (canBlock)
        Obx(() => SwitchRow('Bloquear mouse e teclado de lá',
                icon: Icons.keyboard_outlined,
                detail: 'Ninguém mexe junto com você',
                value: BlockInputState.find(id).value, onChanged: (v) {
              _toggle('${v ? '' : 'un'}block-input');
              BlockInputState.find(id).value = v;
            })),
      Obx(() => _hideScreen(context, PrivacyModeState.find(id))),
      if (_model.keyboard)
        SwitchRow('Bloquear o sistema ao sair',
            icon: Icons.lock_outline,
            detail: 'Pede a senha de quem sentar',
            value: _option('lock-after-session-end'),
            onChanged: _model.viewOnly
                ? null
                : (_) => _toggle('lock-after-session-end')),
      const PanelHeading('Outras opções'),
      if (_allowed('audio'))
        SwitchRow('Ouvir o som de lá',
            icon: Icons.volume_up_outlined,
            value: !_option('disable-audio'),
            onChanged: (_) => _toggle('disable-audio')),
      if (_model.keyboard && _allowed('clipboard'))
        SwitchRow('Copiar aqui e colar lá',
            icon: Icons.content_copy,
            value: !_option('disable-clipboard'),
            onChanged:
                _model.viewOnly ? null : (_) => _toggle('disable-clipboard')),
      SwitchRow('Mostrar números da conexão',
          icon: Icons.speed,
          value: _option('show-quality-monitor'), onChanged: (_) async {
        await _toggle('show-quality-monitor');
        ffi.qualityMonitorModel.checkShowQualityMonitor(_session);
      }),
      if (controls.containsKey(kShortcutActionScreenshot))
        ActionRow('Foto da tela',
            icon: Icons.photo_camera_outlined,
            onTap: controls[kShortcutActionScreenshot]),
      if (ffi.recordingModel.start || _allowed('recording'))
        ActionRow(ffi.recordingModel.start ? 'Parar de gravar' : 'Gravar',
            icon: ffi.recordingModel.start
                ? Icons.stop_circle_outlined
                : Icons.videocam_outlined,
            onTap: ffi.recordingModel.toggle),
      ActionRow('Atualizar a imagem',
          icon: Icons.refresh,
          onTap: () => sessionRefreshVideo(_session, _peer)),
      if (_model.keyboard &&
          _allowed('keyboard') &&
          ffi.elevationModel.showRequestMenu)
        ActionRow('Pedir permissão de administrador',
            icon: Icons.admin_panel_settings_outlined,
            onTap: () =>
                showRequestElevationDialog(_session, ffi.dialogManager)),
      if (controls.containsKey(kShortcutActionRestartRemote))
        ActionRow('Reiniciar o computador de lá',
            icon: Icons.restart_alt,
            onTap: controls[kShortcutActionRestartRemote]),
    ]);
  }

  /// O RustDesk tem mais de um jeito de esconder. O primeiro serve; os outros aparecem para quando
  /// ele não funciona naquele computador.
  Widget _hideScreen(BuildContext context, RxString state) {
    final active = state.value.isNotEmpty;
    final ways = _model.keyboard || active
        ? toolbarPrivacyMode(state, context, id, ffi)
        : <TToggleMenu>[];
    if (ways.isEmpty) return const SizedBox();
    final first = ways.firstWhere((w) => w.value, orElse: () => ways.first);
    return Column(children: [
      SwitchRow('Esconder a tela de lá',
          icon: Icons.visibility_off_outlined,
          detail: 'Quem está lá não vê o que você faz',
          value: active,
          onChanged:
              first.onChanged == null ? null : (v) => first.onChanged!(v)),
      if (!active)
        for (final (i, w) in ways.skip(1).indexed)
          ActionRow(
              'Esconder de outro jeito${ways.length > 2 ? ' (${i + 1})' : ''}',
              icon: Icons.visibility_off_outlined,
              detail: 'Se o de cima não funcionar neste computador',
              onTap: w.onChanged == null ? null : () => w.onChanged!(true)),
    ]);
  }
}

String _text(Widget child) => child is Text ? child.data ?? '' : '';

/// Chaves do RustDesk que só se sabe depois de perguntar ao motor.
class _Later extends StatefulWidget {
  const _Later({required this.load, required this.only});
  final Future<List<TToggleMenu>> Function() load;
  final Set<String> only;

  @override
  State<_Later> createState() => _LaterState();
}

class _LaterState extends State<_Later> {
  List<TToggleMenu> _toggles = [];

  @override
  void initState() {
    super.initState();
    widget.load().then((all) {
      if (!mounted) return;
      setState(() => _toggles = [
            for (final t in all)
              if (widget.only.any((k) => t.actionId?.contains(k) ?? false)) t
          ]);
    });
  }

  @override
  Widget build(BuildContext context) => Column(children: [
        for (final t in _toggles)
          SwitchRow(_text(t.child),
              value: t.value,
              onChanged: t.onChanged == null ? null : (v) => t.onChanged!(v)),
      ]);
}

/// No alto da janela: como está a conexão e há quanto tempo.
class SessionStatus extends StatefulWidget {
  const SessionStatus({super.key, required this.tabs});
  final DesktopTabController tabs;

  @override
  State<SessionStatus> createState() => _SessionStatusState();
}

class _SessionStatusState extends State<SessionStatus> {
  final _since = <String, DateTime>{};
  late final Timer _timer;

  @override
  void initState() {
    super.initState();
    _timer = Timer.periodic(const Duration(seconds: 1), (_) => setState(() {}));
  }

  @override
  void dispose() {
    _timer.cancel();
    super.dispose();
  }

  FFI? get _current {
    final state = widget.tabs.state.value;
    if (state.selected < 0 || state.selected >= state.tabs.length) return null;
    final page = state.tabs[state.selected].page;
    return page is RemotePage ? page.ffiOrNull : null;
  }

  @override
  Widget build(BuildContext context) {
    final ffi = _current;
    if (ffi == null ||
        ffi.ffiModel.pi.isSet.isFalse ||
        ffi.ffiModel.waitForFirstImage.isTrue) {
      return const SizedBox();
    }
    final since =
        _since.putIfAbsent(ffi.sessionId.toString(), () => DateTime.now());
    final delay = int.tryParse(ffi.qualityMonitorModel.data.delay ?? '');
    return Padding(
      padding: const EdgeInsets.symmetric(horizontal: 12),
      child: Row(mainAxisSize: MainAxisSize.min, children: [
        const Icon(Icons.signal_cellular_alt,
            size: 16, color: SessionColors.ink),
        const SizedBox(width: 6),
        Text(connectionQuality(delay),
            style: const TextStyle(
                color: SessionColors.ink,
                fontSize: 13,
                fontWeight: FontWeight.w600)),
        const SizedBox(width: 14),
        Text(elapsed(DateTime.now().difference(since)),
            style: const TextStyle(
                color: SessionColors.muted,
                fontFamily: 'AtkinsonMono',
                fontSize: 13)),
      ]),
    );
  }
}

/// O tema da moldura: sempre escuro, com o amarelo marcando a aba aberta.
ThemeData sessionTheme() {
  final dark = MyTheme.darkTheme;
  return dark.copyWith(
    colorScheme: dark.colorScheme.copyWith(background: SessionColors.bar),
    scaffoldBackgroundColor: SessionColors.bar,
    extensions: [
      ...dark.extensions.values.where((e) => e is! TabbarTheme),
      TabbarTheme.dark.copyWith(
        selectedTabIconColor: AoLadoColors.there,
        unSelectedTabIconColor: SessionColors.muted,
        selectedTextColor: SessionColors.ink,
        unSelectedTextColor: SessionColors.muted,
        dividerColor: SessionColors.line,
        selectedTabBackgroundColor: SessionColors.raised,
      ) as ThemeExtension<dynamic>,
    ],
  );
}

/// O tema de quem usa, para painel e aviso dentro da moldura escura.
ThemeData userTheme() => MyTheme.currentThemeMode() == ThemeMode.dark
    ? MyTheme.darkTheme
    : MyTheme.lightTheme;
