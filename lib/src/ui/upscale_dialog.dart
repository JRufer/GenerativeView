import 'dart:async';
import 'dart:io';
import 'dart:math' as math;

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';

import '../app_state.dart';
import '../platform.dart' show androidLastExits;
import '../core/backends.dart';
import '../core/models.dart';
import '../core/piece_prompts.dart';
import '../theme.dart';
import 'mask_editor.dart' show prepareImageInput;
import 'meta_panel.dart' show toast;
import 'remix_dialog.dart' show openBackendSettings, snapSize;
import 'kit.dart';
import 'sheet.dart';
import '../core/detail_pass.dart';
import 'detail_ui.dart';
import '../detail_run.dart';
import '../render_queue.dart' show detailPassFromJson, detailPassJson, mediaItemFromJson, mediaItemJson;
import 'queue_offer.dart';

/// Open the upscale panel for [item]: which model, how much bigger, and
/// what to do with the metadata. The upscale itself runs on this device in
/// the background; [UpscaleJobs] shows how it is going.
Future<void> openUpscale(BuildContext context, AppState state, MediaItem item, {bool detail = false}) =>
    openUpscaleMany(context, state, [item], detail: detail);

/// The same for several pictures at once: one choice for all of them, and
/// they are upscaled one after another. Videos among them are left out.
/// With [detail], it opens on fixing their faces and hands at their own size.
Future<void> openUpscaleMany(BuildContext context, AppState state, List<MediaItem> targets, {bool detail = false}) async {
  final items = [for (final t in targets) if (!t.isVideo) t];
  if (items.isEmpty) {
    toast(context, 'Videos cannot be upscaled');
    return;
  }
  final UpscaleModels models;
  try {
    models = await state.upscaleModels();
  } catch (e) {
    if (context.mounted) toast(context, 'Upscaling is not available: $e');
    return;
  }
  if (!context.mounted) return;
  await showPanel<void>(
    context,
    title: detail
        ? (items.length == 1 ? 'Fix faces and hands in ${items.single.name}' : 'Fix faces and hands in ${items.length} images')
        : (items.length == 1 ? 'Upscale ${items.single.name}' : 'Upscale ${items.length} images'),
    icon: detail ? Icons.face_retouching_natural : Icons.photo_size_select_large,
    width: 560,
    builder: (context) => UpscalePanel(state: state, items: items, models: models, detail: detail),
  );
}

class UpscalePanel extends StatefulWidget {
  const UpscalePanel({super.key, required this.state, required this.items, required this.models, this.detail = false});
  final AppState state;

  /// Opened to fix faces and hands: at the picture's own size, with the
  /// detail pass on.
  final bool detail;

  /// The pictures to upscale: one, or several, each in turn.
  final List<MediaItem> items;
  final UpscaleModels models;

  @override
  State<UpscalePanel> createState() => _UpscalePanelState();
}

class _UpscalePanelState extends State<UpscalePanel> {
  late String _model = widget.models.models.isEmpty ? '' : widget.models.models.first.id;

  /// The sizes on offer, worked out from the pictures' own sizes: the
  /// largest of them decides, so every one of them fits.
  late final double _maxFactor = maxUpscaleFactor(widget.items, widget.models);
  late final List<double> _factors = upscaleFactors(_maxFactor);
  late final double _maxHires =
      maxHiresScale(widget.items, maxSide: widget.models.maxSide, maxPixels: widget.models.maxPixels);
  late final List<double> _hiresScales = hiresScalesFor(_maxHires);

  /// How much bigger the upscale here is; null when the pictures are
  /// already as large as one can be.
  late double? _factor = () {
    final wanted = widget.state.prefNumber('pref_upscale_size', 2);
    return _factors.contains(wanted) ? wanted : (_factors.isEmpty ? null : _factors.last);
  }();
  late bool _keepMetadata = widget.state.prefFlag('pref_keep_metadata', true);
  bool _busy = false;

  /// Whether a graphics card answers here, once asked; the Photo models
  /// need one.
  GpuStatus? _gpu;

  /// The steps around the model: how much of its size the picture's detail
  /// is taken to be (auto, full, or 2 to 4), how strongly the General model
  /// denoises and how much to sharpen after, both in percent.
  late String _sourceDetail = widget.state.upscaleDetail;
  late double _denoise = widget.state.upscaleDenoise;
  late double _sharpen = widget.state.upscaleSharpen;

  /// What the detail check finds in the (one) picture, once measured.
  int? _measured;

  /// The models as listed: one line for each choice, a choice with
  /// versions under its first.
  List<UpscaleModel> get _choices {
    final seen = <String>{};
    return [
      for (final m in widget.models.models)
        if (seen.add(m.choice)) m,
    ];
  }

  /// The versions of the choice [m] is listed under, if it has any.
  List<UpscaleModel> _versions(UpscaleModel m) => [
    for (final v in widget.models.models)
      if (v.versionOf != null && v.choice == m.choice) v,
  ];

  /// Why a model cannot run here, or null when it can.
  String? _unavailable(UpscaleModel m) {
    if (!m.gpu) return null;
    final gpu = _gpu;
    if (!widget.models.gpuBuilt) return 'Not available: this build has no graphics-card engine.';
    if (gpu == null) return 'Checking for a graphics card…';
    if (gpu.crashed) return 'Turned off: the app stopped last time while the graphics card was in use.';
    if (!gpu.available) return 'Not available: no graphics card answered on this device.';
    return null;
  }

  Future<void> _askGpu({bool retry = false}) async {
    if (!widget.models.models.any((m) => m.gpu) || !widget.models.gpuBuilt) return;
    final gpu = await widget.state.gpuProbe(retry: retry);
    if (!mounted) return;
    setState(() {
      _gpu = gpu;
      // A choice that cannot run here gives way to the first that can.
      final chosen = _chosen;
      if (chosen != null && _unavailable(chosen) != null) {
        _model = widget.models.models.firstWhere((m) => _unavailable(m) == null, orElse: () => chosen).id;
      }
    });
  }

  void _setEnhance({String? detail, double? denoise, double? sharpen}) {
    setState(() {
      _sourceDetail = detail ?? _sourceDetail;
      _denoise = denoise ?? _denoise;
      _sharpen = sharpen ?? _sharpen;
    });
  }

  /// The detail factor in use: as set, or as measured for auto (1 until
  /// it is known).
  int get _shrink => switch (_sourceDetail) {
    'auto' => _measured ?? 1,
    'full' => 1,
    _ => int.tryParse(_sourceDetail) ?? 1,
  };

  /// One line under the size: what the detail check and the passes will
  /// do to get there, when it is more than one run of the model.
  String? _route(MediaItem item, double factor) {
    if (item.width <= 0 || item.height <= 0) return null;
    final k = _shrink;
    final (sw, sh) = ((item.width / k).ceil(), (item.height / k).ceil());
    final (tw, th) = ((item.width * factor).round(), (item.height * factor).round());
    // Each run of the model is 4×.
    var passes = 1;
    var (w, h) = (sw * 4, sh * 4);
    while ((w < tw || h < th) && passes < 6) {
      passes++;
      (w, h) = (w * 4, h * 4);
    }
    final parts = [
      if (k > 1) 'shrunk to $sw × $sh first',
      if (passes > 1) '$passes passes of the 4× model',
    ];
    return parts.isEmpty ? null : parts.join(', then ');
  }

  /// Hires fix: after the upscale here, send it to a server to redraw
  /// lightly at the larger size, adding real detail.
  late bool _refine = widget.state.prefFlag('pref_refine', false);

  /// The server that refines, of those set up.
  String? _server;

  /// How much the server redraws: low, so the picture stays itself.
  double _hiresStrength = hiresDefaultStrength;

  /// How much bigger the refined picture is than the original; 1 sends it
  /// at its own size, with no upscale here.
  late double _hiresScale = defaultHiresScale(widget.items, _hiresScales);

  /// A hires fix in tiles: when, how big, and how much each shares.
  TileMode _tileMode = TileMode.auto;
  int _tile = defaultTileSize;
  int _overlap = defaultTileOverlap;

  /// Faces and hands redrawn up close, and whether that is all (the
  /// picture kept at its own size, nothing upscaled).
  late DetailPass _detail = DetailPass(faces: widget.detail);

  /// What the detail section found in the picture, for the boxes tapped
  /// to be left alone.
  List<DetailRegion> _found = const [];
  late bool _keepSize = widget.detail;

  bool get _detailOffered => widget.state.regionFinder != null && _refinable;

  /// Faces and hands are found here but redrawn on the server, so they
  /// go with the server's part of an upscale: off whenever refining on a
  /// server is off (unless the panel was opened to fix them and nothing
  /// else).
  bool get _detailAllowed => _refine || widget.detail;
  bool get _detailOn => _detailOffered && _detailAllowed && _detail.on;

  /// Only the detail pass: nothing upscaled or refined.
  bool get _detailOnly => _detailOn && _keepSize && !_refine;

  /// The servers set up, in the usual order.
  List<String> get _servers => [
    for (final k in backendNames.keys)
      if ((widget.state.backendUrls[k] ?? '').isNotEmpty) k,
  ];

  /// Whether the server was picked by hand, and is not to be changed.
  bool _serverChosen = false;

  /// The program that made the (first) picture, once its metadata is read.
  String? _made;

  /// Whether any of the pictures can be refined on a server: from its own
  /// generation data, or a prompt described from it.
  bool get _refinable => widget.items.any(widget.state.canRemakeNow);

  @override
  void initState() {
    super.initState();
    if (widget.items.any((i) => !i.generated)) widget.state.knowContent();
    _server = _pickServer();
    // The model last used, if it is still on offer.
    final last = widget.state.prefText('pref_upscale_model', '');
    if (widget.models.models.any((m) => m.id == last)) _model = last;
    _askGpu();
    if (widget.items.length == 1) {
      widget.state.detailScale(widget.items.single).then((k) {
        if (mounted) setState(() => _measured = k);
      }, onError: (Object _) {});
    }
    widget.state.metadata(widget.items.first).then((info) {
      if (!mounted) return;
      _made = madeOn(info.source);
      if (!_serverChosen) setState(() => _server = _pickServer());
    }, onError: (Object _) {});
  }

  /// The one that made the (first) picture, if it is set up, or else the
  /// first that is.
  String? _pickServer() {
    final servers = _servers;
    if (servers.isEmpty) return null;
    return servers.contains(_made) ? _made : servers.first;
  }

  UpscaleModel? get _chosen {
    for (final m in widget.models.models) {
      if (m.id == _model) return m;
    }
    return null;
  }

  Future<void> _start() async {
    final model = _usesModel ? _chosen : null;
    if (_usesModel && model == null) return;
    setState(() => _busy = true);
    // Kept for every upscale made here from now on, the ones a server
    // refines included.
    final prefs = widget.state;
    if (prefs.upscaleDetail != _sourceDetail) prefs.setPref('pref_upscale_detail', _sourceDetail);
    if (prefs.upscaleDenoise != _denoise) prefs.setPref('pref_upscale_denoise', _denoise.round());
    if (prefs.upscaleSharpen != _sharpen) prefs.setPref('pref_upscale_sharpen', _sharpen.round());
    if (model != null) {
      if (prefs.prefText('pref_upscale_model', '') != model.id) prefs.setPref('pref_upscale_model', model.id);
      var ready = widget.state.upscaleFilesNeeded(model).isEmpty;
      if (!ready) ready = await widget.state.downloadUpscaleModel(widget.models, model);
      if (!mounted) return;
      if (!ready) {
        setState(() => _busy = false);
        return;
      }
    }
    final server = _refine ? _server : null;
    final factor = _factor;
    final state = widget.state;
    final detail = _detailOn && _server != null ? _detail : null;
    final skip = [for (final i in _detail.skipped) if (i < _found.length) _found[i]];
    final fixOn = _server;
    // What a server has a part in, if anything does: a hires fix, or faces
    // and hands redrawn, on the pictures as they are or on an upscale made
    // here first.
    ServerUpscalePlan? plan;
    if (_detailOnly && fixOn != null) {
      // Only the detail pass: the picture itself goes, nothing upscaled.
      plan = ServerUpscalePlan(items: widget.items, server: fixOn, refine: false, detail: _detail, skip: skip);
    } else if (server == null && detail != null && fixOn != null) {
      // Upscaled here, then faces and hands redrawn on the upscale, which
      // is not kept without them.
      if (factor == null) {
        setState(() => _busy = false);
        return;
      }
      plan = ServerUpscalePlan(
        items: widget.items,
        server: fixOn,
        refine: false,
        model: model!.id,
        factor: factor,
        keepMetadata: _keepMetadata,
        detail: detail,
        skip: skip,
      );
    } else if (server != null) {
      plan = ServerUpscalePlan(
        items: widget.items,
        server: server,
        refine: true,
        // At its own size the picture itself goes, and nothing is made
        // here. Otherwise the upscale here is made at the size the server
        // redraws at, so what is sent is the model's detail, not a
        // stretched picture.
        model: _hiresScale <= 1 ? null : model!.id,
        factor: _hiresScale,
        keepMetadata: _keepMetadata,
        strength: _hiresStrength,
        scale: _hiresScale,
        tiles: _tileMode,
        tile: _tile,
        overlap: _overlap,
        detail: detail,
        skip: skip,
      );
    }
    if (plan == null) {
      if (factor == null) {
        setState(() => _busy = false);
        return;
      }
      await widget.state.startUpscales(widget.items, model: model!.id, factor: factor, keepMetadata: _keepMetadata);
    } else {
      // Asked first whether it is there: an upscale made here for a server
      // that is off would only be thrown away.
      BackendOffline? down;
      try {
        await probeBackend(plan.server, state.backendUrls[plan.server] ?? '');
      } on BackendOffline catch (e) {
        down = e;
      } catch (_) {
        // There, if not well: sending says what is wrong.
      }
      if (!mounted) return;
      if (down != null) {
        final queue = await offerToQueue(context, state, plan.server, renders: widget.items.length);
        if (!mounted) return;
        if (!queue) {
          setState(() => _busy = false);
          toast(context, '$down');
          return;
        }
        state.renderQueue.addUpscale(plan);
        toast(context, queuedText(plan.server, widget.items.length));
        Navigator.of(context).maybePop();
        return;
      }
      await startServerUpscale(state, plan);
    }
    if (mounted) Navigator.of(context).maybePop();
  }

  /// Whether the button has anything to do: an upscale needs a size on
  /// offer and a model; a hires fix at its own size needs neither here.
  bool get _canStart {
    if (_busy) return false;
    if (_detailOnly) return _server != null;
    final chosen = _chosen;
    final runs = chosen != null && _unavailable(chosen) == null;
    if (_refine && _server != null) return _hiresScale <= 1 || runs;
    return runs && _factor != null;
  }

  /// Whether a model is used at all: not by a hires fix at the picture's
  /// own size.
  bool get _usesModel => !(_refine && _server != null && _hiresScale <= 1);

  Future<void> _setUpServer() async {
    await openBackendSettings(context, widget.state);
    if (!mounted) return;
    setState(() => _server = _servers.contains(_server) ? _server : _pickServer());
  }

  @override
  Widget build(BuildContext context) {
    final item = widget.items.first;
    final many = widget.items.length > 1;
    final refine = _refine && _server != null;
    final factor = _factor ?? 1;
    final (w, h) = refine
        ? hiresSize(item.width, item.height, _hiresScale)
        : ((item.width * factor).round(), (item.height * factor).round());
    final ownSize = refine && _hiresScale <= 1;
    final ext = item.name.contains('.') ? item.name.split('.').last.toLowerCase() : 'png';
    final servers = _servers;
    final body = SingleChildScrollView(
      padding: const EdgeInsets.fromLTRB(18, 0, 18, 18),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Text(
            _detailOnly
                ? 'Faces and hands are found on this device, each redrawn up close on a server, and put back. The rest of the picture is not touched.'
                : 'Upscaled on this device; nothing is uploaded unless you refine on a server.',
            style: const TextStyle(fontSize: 12.5, color: Palette.muted, height: 1.4),
          ),
          if (!_detailOnly) ...[
          const PanelHeading('Model'),
          RadioGroup<String>(
            groupValue: _chosen?.choice ?? _model,
            onChanged: (v) {
              if (_busy || v == null) return;
              final first = widget.models.models.firstWhere((m) => m.choice == v);
              if (_unavailable(first) != null) return;
              setState(() => _model = first.id);
            },
            child: Column(
              children: [
                for (final m in _choices) ...[
                  RadioListTile<String>(
                    key: ValueKey<String>('upscale-model-${m.choice}'),
                    value: m.choice,
                    enabled: !_busy && _unavailable(m) == null,
                    dense: true,
                    contentPadding: EdgeInsets.zero,
                    title: Row(
                      children: [
                        Text(m.name, style: const TextStyle(fontSize: 13.5)),
                        if (m.gpu) ...[
                          const SizedBox(width: 8),
                          Container(
                            padding: const EdgeInsets.symmetric(horizontal: 6, vertical: 1),
                            decoration: BoxDecoration(
                              border: Border.all(color: Palette.line),
                              borderRadius: BorderRadius.circular(4),
                            ),
                            child: const Text(
                              'GPU',
                              style: TextStyle(fontSize: 10.5, fontWeight: FontWeight.w600, color: Palette.muted),
                            ),
                          ),
                        ],
                      ],
                    ),
                    subtitle: Text(
                      [
                        m.detail,
                        _unavailable(m) ??
                            (() {
                              final shown = _chosen?.choice == m.choice ? _chosen! : m;
                              final needed = widget.state.upscaleFilesNeeded(shown, extras: _denoise < 99.5);
                              final runs = m.gpu ? 'Runs on the graphics card.' : 'Runs on the processor.';
                              if (needed.isEmpty) return runs;
                              final bytes = needed.fold(0, (sum, f) => sum + f.bytes);
                              return '$runs ${formatBytes(bytes)}, downloaded once from github.com.';
                            })(),
                      ].join('\n'),
                      key: ValueKey<String>('upscale-model-note-${m.choice}'),
                      style: const TextStyle(fontSize: 12, color: Palette.muted),
                    ),
                  ),
                  // Its versions, when it is the one chosen.
                  if (_chosen?.choice == m.choice && _versions(m).length > 1)
                    Padding(
                      padding: const EdgeInsets.fromLTRB(40, 0, 0, 8),
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.start,
                        children: [
                          Wrap(
                            spacing: 8,
                            runSpacing: 8,
                            children: [
                              for (final v in _versions(m))
                                ChoiceChipButton(
                                  key: ValueKey<String>('upscale-version-${v.id}'),
                                  label: v.version ?? v.name,
                                  selected: _model == v.id,
                                  onTap: _busy ? null : () => setState(() => _model = v.id),
                                ),
                            ],
                          ),
                          const SizedBox(height: 6),
                          Text(
                            [_chosen!.detail, ?_chosen!.credit].join('\n'),
                            key: const ValueKey<String>('upscale-version-note'),
                            style: const TextStyle(fontSize: 12, color: Palette.faint, height: 1.35),
                          ),
                        ],
                      ),
                    ),
                  if (m.gpu && _gpu?.crashed == true)
                    Align(
                      alignment: Alignment.centerLeft,
                      child: Padding(
                        padding: const EdgeInsets.only(left: 32),
                        child: Column(
                          crossAxisAlignment: CrossAxisAlignment.start,
                          children: [
                            if (_gpu!.stage.isNotEmpty)
                              Padding(
                                padding: const EdgeInsets.only(left: 8, right: 8),
                                child: Text(
                                  'It was ${_gpu!.stage}.',
                                  key: const ValueKey<String>('upscale-gpu-stage'),
                                  style: const TextStyle(fontSize: 12, color: Palette.faint, height: 1.35),
                                ),
                              ),
                            Wrap(
                              children: [
                                TextButton(
                                  key: const ValueKey<String>('upscale-gpu-retry'),
                                  onPressed: _busy ? null : () => _askGpu(retry: true),
                                  child: const Text('Try again'),
                                ),
                                TextButton(
                                  key: const ValueKey<String>('upscale-gpu-details'),
                                  onPressed: () async {
                                    final exits = await androidLastExits();
                                    final text = ['GenerativeView graphics card report', 'Stopped while: ${_gpu?.stage ?? ''}', exits].where((l) => l.isNotEmpty).join('\n');
                                    await Clipboard.setData(ClipboardData(text: text));
                                    widget.state.notice('Copied the details');
                                  },
                                  child: const Text('Copy details'),
                                ),
                              ],
                            ),
                          ],
                        ),
                      ),
                    ),
                ],
              ],
            ),
          ),
          ],
          const PanelHeading('Size'),
          Wrap(
            spacing: 8,
            runSpacing: 8,
            children: [
              if (!refine && _detailOn)
                ChoiceChipButton(
                  key: const ValueKey<String>('upscale-factor-same'),
                  label: 'Same size',
                  selected: _keepSize,
                  onTap: _busy ? null : () => setState(() => _keepSize = true),
                ),
              if (!refine)
                for (final f in _factors)
                  ChoiceChipButton(
                    key: ValueKey<String>('upscale-factor-${scaleText(f)}'),
                    label: f == _maxFactor && !upscaleSteps.contains(f) ? '${scaleText(f)}× max' : '${scaleText(f)}×',
                    selected: !_detailOnly && _factor == f,
                    onTap: _busy ? null : () => setState(() {
                      _factor = f;
                      _keepSize = false;
                    }),
                  )
              else
                for (final f in _hiresScales)
                  ChoiceChipButton(
                    key: ValueKey<String>('hires-scale-${scaleText(f)}'),
                    label: f <= 1
                        ? 'Same size'
                        : f == _maxHires && !hiresSteps.contains(f)
                        ? '${scaleText(f)}× max'
                        : '${scaleText(f)}×',
                    selected: _hiresScale == f,
                    onTap: _busy ? null : () => setState(() => _hiresScale = f),
                  ),
            ],
          ),
          if (_detailOnly)
            Padding(
              padding: const EdgeInsets.only(top: 6),
              child: Text(
                many ? 'Each kept at its own size.' : 'Kept at ${item.width} × ${item.height}.',
                key: const ValueKey<String>('upscale-size'),
                style: const TextStyle(fontSize: 12, color: Palette.faint),
              ),
            )
          else if (!refine && _factor == null)
            Padding(
              padding: const EdgeInsets.only(top: 6),
              child: Text(
                many
                    ? 'The largest of these is already as big as an upscale here can be '
                          '(${widget.models.maxSide} on a side). A hires fix at the same size still works.'
                    : 'Already as big as an upscale here can be (${widget.models.maxSide} on a side). '
                          'A hires fix at the same size still works.',
                key: const ValueKey<String>('upscale-too-large'),
                style: const TextStyle(fontSize: 12, color: Palette.faint, height: 1.35),
              ),
            )
          else if (item.width > 0 && !many)
            Padding(
              padding: const EdgeInsets.only(top: 6),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Text(
                    ownSize ? '${item.width} × ${item.height}, redrawn at $w × $h' : '${item.width} × ${item.height} to $w × $h',
                    key: const ValueKey<String>('upscale-size'),
                    style: const TextStyle(fontSize: 12, color: Palette.faint),
                  ),
                  if (!ownSize && _route(item, refine ? _hiresScale : factor) != null)
                    Text(
                      _route(item, refine ? _hiresScale : factor)!,
                      key: const ValueKey<String>('upscale-route'),
                      style: const TextStyle(fontSize: 12, color: Palette.faint),
                    ),
                ],
              ),
            )
          else if (many)
            Padding(
              padding: const EdgeInsets.only(top: 6),
              child: Text(
                refine
                    ? 'Up to ${scaleText(_maxHires)}× for these: the largest of them decides.'
                    : 'Up to ${scaleText(_maxFactor)}× for these: the largest of them decides.',
                key: const ValueKey<String>('upscale-size'),
                style: const TextStyle(fontSize: 12, color: Palette.faint),
              ),
            ),
          if (refine && !ownSize && math.max(w, h) > hiresLargeSide && !usesTiles(_tileMode, w, h))
            const Padding(
              padding: EdgeInsets.only(top: 4),
              child: Text(
                'That is large for most models and graphics cards; a smaller size is gentler on the server.',
                style: TextStyle(fontSize: 12, color: Palette.faint, height: 1.35),
              ),
            ),
          // Refining needs a prompt to redraw with: hidden when no picture
          // has one or can be described for one.
          ValueListenableBuilder<ContentStatus>(
            valueListenable: widget.state.content,
            builder: (context, _, _) => _refinable
                ? Column(
                    crossAxisAlignment: CrossAxisAlignment.stretch,
                    children: [const PanelHeading('Hires fix'), _refineSection(context)],
                  )
                : const SizedBox.shrink(),
          ),
          if (_detailOffered) ...[
            const PanelHeading('Faces and hands'),
            DetailPassSection(
              key: const ValueKey<String>('upscale-detail'),
              pass: _detail,
              onChanged: (p) => setState(() {
                _detail = p;
                if (!p.on) _keepSize = false;
              }),
              finder: widget.state.regionFinder,
              onFound: (found) => _found = found,
              path: many ? null : item.path,
              aspect: item.width > 0 && item.height > 0 ? item.width / item.height : 1,
              enabled: !_busy && _detailAllowed,
            ),
            if (!_detailAllowed)
              const Padding(
                padding: EdgeInsets.only(top: 6),
                child: Text(
                  'Faces and hands are redrawn on a server. Turn on "Then refine on a server" to use them.',
                  key: ValueKey<String>('upscale-detail-needs-server'),
                  style: TextStyle(fontSize: 12, color: Palette.faint, height: 1.35),
                ),
              ),
            if (_detailOn && servers.isEmpty)
              Padding(
                padding: const EdgeInsets.only(top: 8),
                child: Row(
                  children: [
                    const Expanded(child: Text('Redrawing them needs a generation server.', style: TextStyle(fontSize: 12.5, color: Palette.muted))),
                    TextButton(onPressed: _busy ? null : _setUpServer, child: const Text('Set up a server…')),
                  ],
                ),
              ),
          ],
          if (!_detailOnly) ...[
          if (!_detailOnly && _usesModel) ...[
            const SizedBox(height: 14),
            _enhanceSection(context, item, many),
          ],
          const PanelHeading('Metadata'),
          Wrap(
            spacing: 8,
            runSpacing: 8,
            children: [
              ChoiceChipButton(
                key: const ValueKey<String>('upscale-keep-metadata'),
                label: 'Exact copy of the original\'s',
                icon: Icons.content_copy,
                selected: _keepMetadata,
                onTap: _busy ? null : () => setState(() => _keepMetadata = true),
              ),
              ChoiceChipButton(
                key: const ValueKey<String>('upscale-strip-metadata'),
                label: 'None (stripped)',
                icon: Icons.layers_clear_outlined,
                selected: !_keepMetadata,
                onTap: _busy ? null : () => setState(() => _keepMetadata = false),
              ),
            ],
          ),
          Padding(
            padding: const EdgeInsets.only(top: 6),
            child: Text(
              _keepMetadata
                  ? 'The prompt, settings and workflow are carried over byte for byte, so the upscale searches and remixes like the original.'
                  : 'Only the picture: nothing of how it was made goes with it.',
              style: const TextStyle(fontSize: 12, color: Palette.faint, height: 1.35),
            ),
          ),
          ],
          Padding(
            padding: const EdgeInsets.only(top: 6),
            child: Text(
              _detailOnly
                  ? (many
                        ? '${widget.items.length} pictures, one after another, each saved beside its original as name_detail1, in ${AppState.upscaleCollection}'
                        : 'Saved as ${_stem(item.name)}_detail1, with its own prompt and settings, in ${AppState.upscaleCollection}')
                  : _detailOn && !refine && _factor != null
                  ? (many
                        ? '${widget.items.length} pictures, one after another: each upscaled here (not kept), its faces and hands redrawn '
                              'on ${backendNames[_server]}, and saved beside its original as name_detail1, in ${AppState.upscaleCollection}'
                        : 'Upscaled here to ${scaleText(factor)}x (not kept), faces and hands redrawn on ${backendNames[_server]}, '
                              'and saved as ${_stem(item.name)}_detail1, in ${AppState.upscaleCollection}')
                  : ownSize
                  ? (many
                        ? '${widget.items.length} pictures, one after another: each sent to ${backendNames[_server]} at its own size, '
                              'nothing upscaled here, and saved beside its original as name_hires1, in ${AppState.upscaleCollection}'
                        : 'Sent to ${backendNames[_server]} at its own size, nothing upscaled here, and saved as '
                              '${_stem(item.name)}_hires1, in ${AppState.upscaleCollection}')
                  : refine
                  ? (many
                        ? '${widget.items.length} pictures, one after another: each upscaled here (not kept), '
                              'refined on ${backendNames[_server]} and saved beside its original as name_hires1, in ${AppState.upscaleCollection}'
                        : 'Upscaled here to ${scaleText(_hiresScale)}x (not kept), refined on ${backendNames[_server]} '
                              'and saved as ${_stem(item.name)}_hires1, in ${AppState.upscaleCollection}')
                  : _factor == null
                  ? 'Nothing to upscale at this size.'
                  : many
                  ? '${widget.items.length} pictures, one after another, each saved beside its original as name_up${scaleText(factor)}x, in ${AppState.upscaleCollection}'
                  : 'Saved as ${_stem(item.name)}_up${scaleText(factor)}x.$ext, in ${AppState.upscaleCollection}',
              key: const ValueKey<String>('upscale-saved-as'),
              style: const TextStyle(fontSize: 12, color: Palette.faint, height: 1.35),
            ),
          ),
          ValueListenableBuilder<DownloadProgress?>(
            valueListenable: widget.state.upscaleDownload,
            builder: (context, progress, _) {
              if (progress == null) return const SizedBox(height: 16);
              return Padding(
                padding: const EdgeInsets.only(top: 16),
                child: Row(
                  children: [
                    Expanded(
                      child: LinearProgressIndicator(
                        value: progress.total > 0 ? progress.received / progress.total : null,
                        minHeight: 3,
                        backgroundColor: Palette.line,
                        color: Palette.accent,
                      ),
                    ),
                    TextButton(onPressed: widget.state.cancelUpscaleDownload, child: const Text('Cancel')),
                  ],
                ),
              );
            },
          ),
        ],
      ),
    );
    // The server (for a hires fix) and the button, kept at the bottom: the
    // same bar as Remix and Breed.
    return Column(
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Flexible(child: body),
        ServerSendBar(
          state: widget.state,
          backend: _server,
          servers: servers,
          showServers: (_refine || _detailOn) && servers.isNotEmpty,
          chipKey: (k) => ValueKey<String>('hires-server-$k'),
          onBackend: (k) => setState(() {
            _server = k;
            _serverChosen = true;
          }),
          onServersChanged: () {
            if (mounted) setState(() {});
          },
          actionKey: const ValueKey<String>('upscale-start'),
          icon: Icons.photo_size_select_large,
          onSend: _canStart ? _start : null,
          action: _detailOnly
              ? (many ? 'Fix ${widget.items.length}' : 'Fix faces and hands')
              : _detailOn
              ? (refine ? 'Upscale, refine and fix' : 'Upscale and fix')
              : ownSize
              ? (many ? 'Refine ${widget.items.length}' : 'Refine')
              : _chosen != null && widget.state.upscaleFilesNeeded(_chosen!, extras: _denoise < 99.5).isNotEmpty
              ? (refine ? 'Download, upscale and refine' : 'Download and upscale')
              : refine
              ? (many ? 'Upscale and refine ${widget.items.length}' : 'Upscale and refine')
              : many
              ? 'Upscale ${widget.items.length}'
              : 'Upscale',
        ),
      ],
    );
  }

  static String _stem(String name) => name.replaceFirst(RegExp(r'\.[^.]+$'), '');

  /// The steps around the model, folded away to one line: source detail,
  /// denoise (the General model's) and sharpen.
  Widget _enhanceSection(BuildContext context, MediaItem item, bool many) {
    final general = _chosen?.files.any((f) => f.file.contains('-wdn-')) ?? false;
    final detailText = switch (_sourceDetail) {
      'auto' => 'auto',
      'full' => 'full',
      _ => '÷$_sourceDetail',
    };
    final changed = _sourceDetail != 'auto' || (general && _denoise < 99.5) || _sharpen > 0;
    final summary = [
      'Source detail $detailText',
      if (general) 'Denoise ${_denoise.round()}%',
      _sharpen > 0 ? 'Sharpen ${_sharpen.round()}%' : 'Sharpen off',
    ].join(' · ');
    final measured = _measured;
    final detailNote = switch (_sourceDetail) {
      'auto' => many
          ? 'Each picture is checked: one that was enlarged before is shrunk to its real detail first, so the model has something to work from.'
          : measured == null
          ? 'Checks whether the picture was enlarged before, and shrinks it to its real detail first.'
          : measured > 1
          ? 'This picture looks enlarged $measured× already, so it is shrunk to '
                '${(item.width / measured).ceil()} × ${(item.height / measured).ceil()} first and the model works from its real detail.'
          : 'This picture is at full detail: nothing is shrunk.',
      'full' => 'The picture goes to the model as it is.',
      _ => 'Shrunk $_sourceDetail× first: for a picture you know was enlarged that much.',
    };
    Widget slider(String name, String key, double value, String shown, ValueChanged<double>? onChanged, String note) {
      return Opacity(
        opacity: onChanged == null ? 0.45 : 1,
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            Row(
              children: [
                Text(name, style: const TextStyle(fontSize: 13)),
                const Spacer(),
                Text(
                  shown,
                  key: ValueKey<String>('$key-value'),
                  style: const TextStyle(fontSize: 13, color: Palette.muted, fontFeatures: [FontFeature.tabularFigures()]),
                ),
              ],
            ),
            Slider(
              key: ValueKey<String>(key),
              value: value,
              min: 0,
              max: 100,
              divisions: 20,
              label: shown,
              onChanged: onChanged,
            ),
            Text(note, style: const TextStyle(fontSize: 11.5, color: Palette.faint, height: 1.35)),
          ],
        ),
      );
    }

    return FoldSection(
      label: 'Enhance',
      summary: summary,
      summaryKey: const ValueKey<String>('upscale-enhance-summary'),
      toggleKey: const ValueKey<String>('upscale-enhance'),
      highlight: changed,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          const SizedBox(height: 8),
          const Text('Source detail', style: TextStyle(fontSize: 13)),
          const SizedBox(height: 8),
          Wrap(
            spacing: 8,
            runSpacing: 8,
            children: [
              for (final (value, label) in const [('auto', 'Auto'), ('full', 'Full'), ('2', '÷2'), ('3', '÷3'), ('4', '÷4')])
                ChoiceChipButton(
                  key: ValueKey<String>('upscale-detail-$value'),
                  label: label,
                  selected: _sourceDetail == value,
                  onTap: _busy ? null : () => _setEnhance(detail: value),
                ),
            ],
          ),
          const SizedBox(height: 6),
          Text(
            detailNote,
            key: const ValueKey<String>('upscale-detail-note'),
            style: const TextStyle(fontSize: 11.5, color: Palette.faint, height: 1.35),
          ),
          const SizedBox(height: 14),
          slider(
            'Denoise',
            'upscale-denoise',
            _denoise,
            '${_denoise.round()}%',
            _busy || !general ? null : (v) => _setEnhance(denoise: v),
            general
                ? 'Lower keeps more of the picture\'s grain and texture; 100% is the cleanest.'
                : 'The General model only.',
          ),
          const SizedBox(height: 14),
          slider(
            'Sharpen',
            'upscale-sharpen',
            _sharpen,
            _sharpen > 0 ? '${_sharpen.round()}%' : 'Off',
            _busy ? null : (v) => _setEnhance(sharpen: v),
            'Crisps edges after resizing. Off by default.',
          ),
        ],
      ),
    );
  }

  /// The switch for hires fix, and when it is on, the server and how much
  /// it redraws.
  Widget _refineSection(BuildContext context) {
    final servers = _servers;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        SwitchListTile(
          key: const ValueKey<String>('hires-switch'),
          value: _refine,
          dense: true,
          contentPadding: EdgeInsets.zero,
          title: const Text('Then refine on a server', style: TextStyle(fontSize: 13.5)),
          subtitle: Text(
            'Redrawn lightly at the larger size with its own prompt and seed, so the server adds real detail.'
            '${widget.items.any((i) => !i.generated) ? ' One with no generation data gets a prompt described from it.' : ''}',
            style: const TextStyle(fontSize: 12, color: Palette.muted, height: 1.35),
          ),
          onChanged: _busy ? null : (v) => setState(() => _refine = v),
        ),
        if (_refine && servers.isEmpty)
          Row(
            children: [
              const Expanded(
                child: Text('No generation server is set up yet.', style: TextStyle(fontSize: 12.5, color: Palette.muted)),
              ),
              TextButton(
                key: const ValueKey<String>('hires-set-up'),
                onPressed: _busy ? null : _setUpServer,
                child: const Text('Set up a server…'),
              ),
            ],
          ),
        if (_refine && servers.isNotEmpty) ...[
          const SizedBox(height: 6),
          Row(
            children: [
              const Text('Denoising strength', style: TextStyle(fontSize: 13)),
              const Spacer(),
              Text(
                _hiresStrength.toStringAsFixed(2),
                key: const ValueKey<String>('hires-strength-value'),
                style: const TextStyle(
                  fontSize: 13,
                  fontWeight: FontWeight.w600,
                  color: Palette.accent,
                  fontFeatures: [FontFeature.tabularFigures()],
                ),
              ),
            ],
          ),
          SliderTheme(
            data: SliderTheme.of(context).copyWith(activeTrackColor: Palette.accent, thumbColor: Palette.accent),
            child: Slider(
              key: const ValueKey<String>('hires-strength'),
              value: _hiresStrength,
              min: hiresMinStrength,
              max: hiresMaxStrength,
              divisions: ((hiresMaxStrength - hiresMinStrength) / 0.05).round(),
              label: _hiresStrength.toStringAsFixed(2),
              onChanged: _busy ? null : (v) => setState(() => _hiresStrength = v),
            ),
          ),
          const Text(
            'Around 0.3 adds detail; higher starts to change faces and shapes.',
            style: TextStyle(fontSize: 11.5, color: Palette.faint, height: 1.35),
          ),
          if (_hiresScale > 1) ...[
            const SizedBox(height: 14),
            Builder(
              builder: (context) {
                final item = widget.items.first;
                final (w, h) = hiresSize(item.width, item.height, _hiresScale);
                return TilesSection(
                  mode: _tileMode,
                  tile: _tile,
                  overlap: _overlap,
                  width: w,
                  height: h,
                  wholeAllowed: !tooLargeWhole(w, h),
                  path: widget.items.length == 1 ? item.path : null,
                  aspect: item.width > 0 && item.height > 0 ? item.width / item.height : 1,
                  enabled: !_busy,
                  onChanged: (mode, tile, overlap) => setState(() {
                    _tileMode = mode;
                    _tile = tile;
                    _overlap = overlap;
                  }),
                );
              },
            ),
          ],
        ],
      ],
    );
  }
}

/// The sizes an upscale here is offered at, as far as the picture allows;
/// past the last of these that fits, the largest it may be is offered too.
const List<double> upscaleSteps = [1.5, 2, 3, 4, 6, 8, 12, 16];

/// The same for a hires fix. 1 is the picture at its own size: redrawn by
/// the server with nothing upscaled here first.
const List<double> hiresSteps = [1, 1.25, 1.5, 2, 3, 4, 5];

/// The most a hires fix makes a picture larger.
const double hiresMaxScale = 5;

/// The largest a hires fix is made at, on a side and in all, where the core
/// does not say: the largest upscale made here. Past [hiresMaxSide] it goes
/// to the server in tiles (see [usesTiles]).
const int hiresTiledMaxSide = 8192;
const int hiresTiledMaxPixels = 40000000;

/// The sizes of [items] that are known, as (width, height).
Iterable<(int, int)> _sizes(List<MediaItem> items) => [
  for (final i in items)
    if (i.width > 0 && i.height > 0) (i.width, i.height),
];

/// How many times larger [items] may all be upscaled here, by
/// [models]' limits: the largest of them decides. To a tenth, rounded down,
/// and checked as the core checks it (sizes rounded), so what is offered
/// is made. Below 1.1 there is nothing worth offering, and it answers 1.
/// Pictures of unknown size leave it at 4, the model's own factor.
double maxUpscaleFactor(List<MediaItem> items, UpscaleModels models) {
  final sizes = _sizes(items).toList();
  if (sizes.isEmpty) return math.min(4.0, models.maxFactor);
  bool fits(double f) => sizes.every((s) {
    final (w, h) = ((s.$1 * f).round(), (s.$2 * f).round());
    return math.max(w, h) <= models.maxSide && w * h <= models.maxPixels;
  });
  var tenths = (models.maxFactor * 10).floor();
  for (final (w, h) in sizes) {
    final bySide = models.maxSide / math.max(w, h);
    final byPixels = math.sqrt(models.maxPixels / (w * h));
    tenths = math.min(tenths, (math.min(bySide, byPixels) * 10).floor());
  }
  while (tenths > 10 && !fits(tenths / 10)) {
    tenths--;
  }
  return tenths >= 11 ? tenths / 10 : 1.0;
}

/// The factors to offer up to [max]: the steps that fit, and [max] itself
/// when it is past the last of them by 0.2 or more. None when
/// [max] is 1.
List<double> upscaleFactors(double max) {
  final out = [for (final f in upscaleSteps) if (f <= max) f];
  // (0.15, not 0.2: tenths are not exact, and 1.7 − 1.5 comes out under 0.2.)
  if (max > 1 && (out.isEmpty || max - out.last > 0.15)) out.add(max);
  return out;
}

/// How many times larger a hires fix of [items] may be: as far as the
/// largest upscale made here ([maxSide] on a side, [maxPixels] in all)
/// allows for the largest of them, to a twentieth, rounded down, never past
/// [hiresMaxScale] and never below 1 (the picture at its own size). A size
/// past what a server draws whole is sent in tiles. Pictures of unknown
/// size leave it at 2.
double maxHiresScale(List<MediaItem> items, {int maxSide = hiresTiledMaxSide, int maxPixels = hiresTiledMaxPixels}) {
  final sizes = _sizes(items).toList();
  if (sizes.isEmpty) return 2;
  var twentieths = (hiresMaxScale * 20).round();
  for (final (w, h) in sizes) {
    final bySide = maxSide / math.max(w, h);
    final byPixels = math.sqrt(maxPixels / (w * h));
    twentieths = math.min(twentieths, (math.min(bySide, byPixels) * 20).floor());
  }
  bool within(int w, int h) => math.max(w, h) <= maxSide && w * h <= maxPixels;
  // Both the size the server redraws at and the upscale made here for it,
  // which the core checks before it is rounded to a size servers take.
  bool fits(double f) => sizes.every((s) {
    final (w, h) = hiresSize(s.$1, s.$2, f);
    return within(w, h) && within((s.$1 * f).round(), (s.$2 * f).round());
  });
  while (twentieths > 20 && !fits(twentieths / 20)) {
    twentieths--;
  }
  return math.max(20, twentieths) / 20;
}

/// The hires sizes to offer up to [max], as [upscaleFactors] does.
List<double> hiresScalesFor(double max) {
  final out = [for (final f in hiresSteps) if (f <= max) f];
  if (max - out.last > 0.075) out.add(max);
  return out;
}

/// Where the hires size starts: 2× where it fits without being heavy for the
/// server ([hiresLargeSide]), else the largest of [scales] that is not, else
/// the picture's own size.
double defaultHiresScale(List<MediaItem> items, List<double> scales) {
  final sizes = _sizes(items).toList();
  bool light(double f) => sizes.every((s) {
    final (w, h) = hiresSize(s.$1, s.$2, f);
    return math.max(w, h) <= hiresLargeSide;
  });
  final ok = [for (final f in scales) if (f <= 2 && (f <= 1 || light(f))) f];
  return ok.isEmpty ? scales.first : ok.last;
}

/// Denoising strength for a hires fix: where it starts, and how far it goes.
const double hiresDefaultStrength = 0.35;
const double hiresMinStrength = 0.1;
const double hiresMaxStrength = 0.7;

/// A long side past this is heavy going for most servers.
const int hiresLargeSide = 2560;

/// `1.5` or `2`, as a size is written.
String scaleText(double f) => f == f.roundToDouble() ? '${f.round()}' : '$f';

/// The size a hires fix of a [width] × [height] picture is made at: [scale]
/// times as big, rounded to a size every server takes.
(int, int) hiresSize(int width, int height, double scale) =>
    (snapSize((width * scale).round()), snapSize((height * scale).round()));

/// The server a picture from [source] was made on, as [backendNames] names
/// it; null for anything else.
String? madeOn(String source) => switch (source) {
  'comfyui' => 'comfyui',
  'invokeai' => 'invokeai',
  'a1111' || 'forge' => 'forge',
  _ => null,
};

/// What an upscale does with a server: a hires fix, or faces and hands
/// redrawn, on [items] as they are or on an upscale of each made here
/// first. All of it in one piece, so it can be started now or kept in the
/// render queue until the server is online.
class ServerUpscalePlan {
  const ServerUpscalePlan({
    required this.items,
    required this.server,
    required this.refine,
    this.model,
    this.factor = 1,
    this.keepMetadata = true,
    this.strength = hiresDefaultStrength,
    this.scale = 1,
    this.tiles = TileMode.auto,
    this.tile = defaultTileSize,
    this.overlap = defaultTileOverlap,
    this.detail,
    this.skip = const [],
  });

  final List<MediaItem> items;

  /// The server's kind: `comfyui`, `invokeai` or `forge`.
  final String server;

  /// A hires fix; otherwise only the [detail] pass.
  final bool refine;

  /// The model each picture is upscaled with here first, [factor] times;
  /// null to send the pictures as they are.
  final String? model;
  final double factor;
  final bool keepMetadata;

  /// The hires fix: how much is redrawn, how much bigger than the
  /// original, and how it is cut into tiles.
  final double strength;
  final double scale;
  final TileMode tiles;
  final int tile;
  final int overlap;

  /// Faces and hands redrawn too; the regions in [skip] left alone (only
  /// for a single picture: they are places in that picture).
  final DetailPass? detail;
  final List<DetailRegion> skip;

  Map<String, Object?> toJson() => {
    'items': [for (final i in items) mediaItemJson(i)],
    'server': server,
    'refine': refine,
    'model': model,
    'factor': factor,
    'keep_metadata': keepMetadata,
    'strength': strength,
    'scale': scale,
    'tiles': tiles.name,
    'tile': tile,
    'overlap': overlap,
    'detail': detail == null ? null : detailPassJson(detail!),
    'skip': [
      for (final r in skip)
        {'kind': r.kind.name, 'box': [r.box.left, r.box.top, r.box.right, r.box.bottom], 'score': r.score},
    ],
  };

  factory ServerUpscalePlan.fromJson(Map<String, dynamic> j) {
    int whole(Object? v) => v is num ? v.toInt() : 0;
    double number(Object? v, double fallback) => v is num ? v.toDouble() : fallback;
    final detail = j['detail'];
    return ServerUpscalePlan(
      items: [
        for (final i in (j['items'] as List? ?? const []))
          if (i is Map<String, dynamic>) mediaItemFromJson(i),
      ],
      server: j['server'] as String? ?? '',
      refine: j['refine'] == true,
      model: j['model'] as String?,
      factor: number(j['factor'], 1),
      keepMetadata: j['keep_metadata'] != false,
      strength: number(j['strength'], hiresDefaultStrength),
      scale: number(j['scale'], 1),
      tiles: TileMode.values.asNameMap()[j['tiles']] ?? TileMode.auto,
      tile: j['tile'] is num ? whole(j['tile']) : defaultTileSize,
      overlap: j['overlap'] is num ? whole(j['overlap']) : defaultTileOverlap,
      detail: detail is Map<String, dynamic> ? detailPassFromJson(detail) : null,
      skip: [
        for (final r in (j['skip'] as List? ?? const []))
          if (r is Map<String, dynamic> && r['box'] is List && (r['box'] as List).length == 4)
            DetailRegion(
              DetailKind.values.asNameMap()[r['kind']] ?? DetailKind.face,
              Rect.fromLTRB(
                number((r['box'] as List)[0], 0),
                number((r['box'] as List)[1], 0),
                number((r['box'] as List)[2], 0),
                number((r['box'] as List)[3], 0),
              ),
              number(r['score'], 0),
            ),
      ],
    );
  }
}

/// Carry out [plan]: each picture upscaled here first when the plan has a
/// model, then sent to the server. How it goes shows on the round button.
Future<void> startServerUpscale(AppState state, ServerUpscalePlan plan) async {
  final server = plan.server;
  final name = backendNames[server] ?? server;
  final skip = plan.items.length == 1 ? plan.skip : const <DetailRegion>[];
  final model = plan.model;
  final UpscaleThen then;
  final String label;
  if (plan.refine) {
    then = (original, upscaled) => refineUpscale(state, original, upscaled,
        kind: server, strength: plan.strength, scale: plan.scale, tiles: plan.tiles, tile: plan.tile, overlap: plan.overlap,
        detail: plan.detail, skip: skip);
    label = model == null ? 'refining on $name' : 'then refined on $name';
  } else {
    final pass = plan.detail ?? const DetailPass();
    then = (original, path) => runDetailOn(state, original, path, kind: server, pass: pass, skip: skip);
    label = model == null ? 'faces and hands on $name' : 'then faces and hands on $name';
  }
  if (model == null) {
    unawaited(state.startWithoutUpscale(plan.items, then, label: label));
  } else {
    await state.startUpscales(plan.items, model: model, factor: plan.factor, keepMetadata: plan.keepMetadata, then: then, thenLabel: label);
  }
}

/// Why a hires fix was not sent, though its upscale was made.
class HiresNotSent implements Exception {
  const HiresNotSent(this.message);
  final String message;
  @override
  String toString() => message;
}

/// Hires fix, the second half: send [upscaled] (the upscale of [original]
/// made here) to the server [kind] as image to image, with [original]'s own
/// prompt, settings and seed, at [scale] times [original]'s size and
/// [strength]. What comes back is saved beside [original] as
/// `name_hires1.png` and put in the upscale collection. [upscaled] has been
/// read by the time this answers, so the caller may delete it.
/// Answers with a line to show; throws [HiresNotSent] (or the server's own
/// error) when it cannot be sent.
Future<String?> refineUpscale(
  AppState state,
  MediaItem original,
  String upscaled, {
  required String kind,
  required double strength,
  required double scale,
  TileMode tiles = TileMode.whole,
  int tile = defaultTileSize,
  int overlap = defaultTileOverlap,
  DetailPass? detail,
  List<DetailRegion> skip = const [],
}) async {
  final name = backendNames[kind] ?? kind;
  // Faces and hands redrawn on what comes back, when asked for.
  RemixTicket fixed(RemixTicket t, GenInfo info) => detail == null || !detail.on
      ? t
      : withDetailPass(t, state, kind: kind, base: state.backendUrls[kind] ?? '', info: info, prompt: info.prompt, negative: info.negative, pass: detail, skip: skip);
  final base = state.backendUrls[kind] ?? '';
  if (base.isEmpty) throw HiresNotSent('not refined: $name is no longer set up');
  final GenInfo info;
  try {
    // Its own generation data or, with none, a prompt described from it.
    final recipe = await state.remakeRecipe(original);
    if (recipe == null) throw HiresNotSent('not refined: it has no generation data to refine with');
    info = recipe;
  } on HiresNotSent {
    rethrow;
  } catch (_) {
    throw HiresNotSent('not refined: its generation data could not be read');
  }
  if (backendSupport(info)[kind] != null) {
    throw HiresNotSent('not refined: it has no generation data to refine with');
  }
  var (w, h) = (original.width, original.height);
  if (w <= 0 || h <= 0) (w, h) = recipeSize(info);
  if (w <= 0 || h <= 0) throw HiresNotSent('not refined: its size is not known');
  final (width, height) = hiresSize(w, h, scale);
  if (usesTiles(tiles, width, height)) {
    final ticket = await _refineInTiles(state, original, upscaled, info,
        kind: kind, base: base, strength: strength, width: width, height: height, tile: tile, overlap: overlap);
    state.collectRemix(original, fixed(ticket, info), label: 'hires');
    return 'Hires fix of ${original.name} at $width × $height: ${ticket.message}';
  }
  final ImageInput init;
  try {
    init = await prepareImageInput(path: upscaled, width: width, height: height, strength: strength, ops: const []);
  } catch (e) {
    throw HiresNotSent('not refined: could not read the upscale ($e)');
  }
  final seed = int.tryParse(info.seed.trim());
  final RemixTicket ticket;
  try {
    ticket = await sendRemix(
      kind,
      base,
      Remix(
      info: info,
      prompt: info.prompt,
      negative: info.negative,
      seed: seed ?? 0,
      randomSeed: seed == null,
      count: 1,
      width: width,
      height: height,
      init: init,
    ),
    );
  } catch (e) {
    throw HiresNotSent('$name did not take the refine: $e');
  }
  state.collectRemix(original, fixed(ticket, info), label: 'hires');
  // What the server was given, model stand-ins and LoRAs left out included.
  return 'Hires fix of ${original.name} at $width × $height: ${ticket.message}';
}

/// A hires fix sent in tiles: [upscaled] cut into overlapping tiles of
/// [tile] pixels, each redrawn on the server as an ordinary image to image
/// job with a seed of its own and only the part of the prompt about the
/// look of the whole picture, never its subjects (see [piecePrompts]), and
/// put back together here, each held to the tile it was cut as, carrying
/// the original's metadata.
///
/// One ticket for all of it, bringing back the one picture, and saying how
/// many tiles are still out as they land. It cannot be picked up again
/// after the app is closed, since the tiles are put together here.
Future<RemixTicket> _refineInTiles(
  AppState state,
  MediaItem original,
  String upscaled,
  GenInfo info, {
  required String kind,
  required String base,
  required double strength,
  required int width,
  required int height,
  required int tile,
  required int overlap,
}) async {
  final name = backendNames[kind] ?? kind;
  final plan = [
    for (final r in planTiles(width, height, tile: tile, overlap: overlap))
      {'x': r.left.round(), 'y': r.top.round(), 'w': r.width.round(), 'h': r.height.round()},
  ];
  final dir = await Directory.systemTemp.createTemp('gv-tiles-');
  void tidy() {
    try {
      dir.deleteSync(recursive: true);
    } catch (_) {}
  }

  final List<String> pieces;
  try {
    final reply = await state.core.call('tiles_split', {'path': upscaled, 'width': width, 'height': height, 'tiles': plan, 'dir': dir.path});
    pieces = [for (final p in (reply as Map)['paths'] as List) '$p'];
  } catch (e) {
    tidy();
    throw HiresNotSent('not refined: could not cut the upscale into tiles ($e)');
  }
  final seed = int.tryParse(info.seed.trim());
  // No tile is asked for the prompt's subjects, or it grows a whole one of
  // its own: a face in the sky.
  final prompts = await piecePrompts(
    state.core.call,
    path: upscaled,
    prompt: info.prompt,
    boxes: [
      for (final t in plan) [t['x']!, t['y']!, t['x']! + t['w']!, t['y']! + t['h']!],
    ],
    subjects: false,
  );
  final tickets = <RemixTicket>[];
  try {
    tickets.addAll(await Future.wait([
      for (var i = 0; i < plan.length; i++)
        File(pieces[i]).readAsBytes().then((bytes) => sendRemix(
              kind,
              base,
              Remix(
                info: info,
                prompt: prompts[i],
                negative: info.negative,
                // A seed to each tile: the same noise in every one draws
                // the same shapes in every one.
                seed: (seed ?? 0) + i,
                randomSeed: seed == null,
                count: 1,
                width: plan[i]['w']!,
                height: plan[i]['h']!,
                init: ImageInput(image: bytes, strength: strength),
              ),
            )),
    ]));
  } catch (e) {
    for (final t in tickets) {
      t.stop();
      unawaited(cancelRemix(kind, base, t.jobs).catchError((Object _) {}));
    }
    tidy();
    throw HiresNotSent('$name did not take the tiles: $e');
  }
  final left = StreamController<int>();
  var stopped = false;
  Stream<RemixImage> results() async* {
    try {
      var out = plan.length;
      final back = await Future.wait([
        for (var i = 0; i < tickets.length; i++)
          tickets[i].results.first.then((image) async {
            final path = '${dir.path}/done-$i.${image.extension}';
            await File(path).writeAsBytes(image.bytes, flush: true);
            if (!left.isClosed) left.add(--out);
            return path;
          }),
      ]);
      if (stopped) return;
      final merged = '${dir.path}/merged.png';
      await state.core.call('tiles_merge', {
        'source': original.path,
        'width': width,
        'height': height,
        'dest': merged,
        'tiles': [
          // Each with the tile as it was cut, which the core holds the
          // redraw to: its detail is taken, a change of colour or a new
          // thing drawn into it is not.
          for (var i = 0; i < plan.length; i++) {'path': back[i], 'before': pieces[i], ...plan[i]},
        ],
      });
      yield RemixImage(await File(merged).readAsBytes());
    } finally {
      await left.close();
      tidy();
    }
  }

  return RemixTicket(
    'Sent ${plan.length} tiles of $tile to $name',
    plan.length,
    results(),
    kind: kind,
    base: base,
    remaining: left.stream,
    stop: () {
      stopped = true;
      for (final t in tickets) {
        t.stop();
        unawaited(cancelRemix(kind, base, t.jobs).catchError((Object _) {}));
      }
    },
  );
}
