import 'package:flutter/material.dart';
import 'package:flutter/rendering.dart' show ScrollCacheExtent;
import 'package:flutter/services.dart';

import '../app_state.dart';
import '../core/models.dart';
import '../core/presets.dart';
import '../core/taste.dart';
import '../theme.dart';
import 'audience_widgets.dart' show AudienceRow;
import 'civitai_sheet.dart';
import 'context_menu.dart';
import 'notes_widgets.dart';
import 'describe_card.dart';
import 'presets_ui.dart';
import 'prompt_check.dart';
import 'remix_dialog.dart';
import 'toast.dart';
import 'upscale_dialog.dart';

/// Say something briefly at the foot of the window.
void toast(BuildContext context, String message) {
  final messenger = ScaffoldMessenger.maybeOf(context);
  if (messenger == null) return;
  messenger
    ..hideCurrentSnackBar()
    ..showSnackBar(
      toastBar(messenger, message, duration: const Duration(milliseconds: 1100), width: 260),
    );
}

/// Say that something failed: a message that stays long enough to read,
/// until tapped, and can be copied whole.
void failureToast(BuildContext context, String message) {
  final messenger = ScaffoldMessenger.maybeOf(context);
  if (messenger == null) return;
  messenger
    ..hideCurrentSnackBar()
    ..showSnackBar(
      toastBar(
        messenger,
        message,
        duration: const Duration(seconds: 30),
        action: SnackBarAction(label: 'Copy', onPressed: () => Clipboard.setData(ClipboardData(text: message))),
      ),
    );
}

/// Copy [text] and say so briefly.
void copyText(BuildContext context, String text, String what) {
  Clipboard.setData(ClipboardData(text: text));
  toast(context, 'Copied $what');
}

/// The search field a setting can be filtered by exactly, if it has one.
String? _settingField(String name) => switch (name.toLowerCase()) {
  'steps' => 'steps',
  'cfg' || 'cfg scale' => 'cfg',
  'sampler' => 'sampler',
  'scheduler' => 'scheduler',
  _ => null,
};

/// From this width a panel that is wider than it is tall lays its sections
/// out in two columns.
const double _twoColumnWidth = 640;

/// How the selected image was made, or for one no generator made, what a
/// photo editor would say: camera, exposure, and every tag. Every value is a tap target that copies
/// itself; a right click or a press-and-hold on the seed, a model, a LoRA or
/// a sampler setting offers to show only the images that share it. Sits
/// beside the content, or under it in a portrait window.
class MetaPanel extends StatefulWidget {
  const MetaPanel({super.key, required this.state});
  final AppState state;

  @override
  State<MetaPanel> createState() => _MetaPanelState();
}

class _MetaPanelState extends State<MetaPanel> {
  final ScrollController _scroll = ScrollController();
  GenInfo? _info;
  String? _shownVersion;
  String? _wantedVersion;
  Object? _error;

  @override
  void initState() {
    super.initState();
    widget.state.addListener(_sync);
    _sync();
  }

  @override
  void dispose() {
    widget.state.removeListener(_sync);
    _scroll.dispose();
    super.dispose();
  }

  void _sync() {
    final item = widget.state.selected;
    final version = item == null
        ? null
        : '${item.path}/${item.mtime}/${item.size}';
    if (version == _wantedVersion) return;
    _wantedVersion = version;
    if (item == null) {
      if (mounted) {
        setState(() {
          _info = null;
          _shownVersion = null;
          _error = null;
        });
      }
      return;
    }
    widget.state
        .metadata(item)
        .then(
          (info) {
            if (!mounted || _wantedVersion != version) return;
            setState(() {
              _info = info;
              _shownVersion = version;
              _error = null;
            });
          },
          onError: (Object e) {
            if (!mounted || _wantedVersion != version) return;
            setState(() {
              _info = null;
              _shownVersion = version;
              _error = e;
            });
          },
        );
  }

  /// Offer to narrow the grid to the images that match [query], and, for a
  /// model or LoRA, to look it up on Civitai.
  Future<void> _offerFilter(
    Offset position,
    String label,
    String query, {
    ({String name, String hash, String kind})? civitai,
  }) async {
    final choice = await showContextMenu<String>(context, position, [
      MenuEntry('filter', label, Icons.filter_alt_outlined),
      if (civitai != null) const MenuEntry('civitai', 'Look up on Civitai', Icons.travel_explore),
    ]);
    if (!mounted) return;
    if (choice == 'filter') widget.state.applyFilter(query);
    if (choice == 'civitai' && civitai != null) {
      await openCivitai(context, name: civitai.name, hash: civitai.hash, kind: civitai.kind);
    }
  }

  /// The menu of a prompt: show the pictures made with exactly it, or
  /// remix it.
  /// [match] is what the filter compares against when it differs from the
  /// text shown (a NovelAI base prompt: search keeps its characters too).
  Future<void> _promptMenu(Offset position, String field, String text, MediaItem item, {String? match}) async {
    final negative = field == 'fullneg';
    final choice = await showContextMenu<String>(context, position, [
      MenuEntry(
        'filter',
        negative ? 'Show only images with this negative prompt' : 'Show only images with this prompt',
        Icons.filter_alt_outlined,
      ),
      const MenuEntry('remix', 'Edit and remix… (R)', Icons.auto_fix_high),
      const MenuEntry('preset', 'Save as preset…', Icons.bookmark_add_outlined),
    ]);
    if (!mounted) return;
    if (choice == 'filter') widget.state.applyFilter(exactTerm(field, match ?? text));
    if (choice == 'remix') {
      await openRemix(context, widget.state, item);
    } else if (choice == 'preset') {
      await openSavePreset(context, widget.state, Preset(id: '', name: '', prompt: negative ? null : text, negative: negative ? text : null));
    }
  }

  /// The hash saved with the model called [name], if any.
  static String _hashOf(GenInfo info, String name) {
    for (final m in info.models) {
      if (m.name == name && m.hash.isNotEmpty) return m.hash;
    }
    return '';
  }

  @override
  Widget build(BuildContext context) {
    final item = widget.state.selected;
    final info = _info;
    if (item == null) {
      return const _PanelMessage('Select an image to see how it was made.');
    }
    if (_error != null) {
      return _PanelMessage('Could not read this file.\n$_error');
    }
    if (info == null || _shownVersion == null) {
      return const SizedBox.expand();
    }
    // What it is and what was asked for …
    final state = widget.state;
    final photo = info.photo;
    final camera = photo != null && photo.hasExif;
    Widget describe() => DescribeCard(
      key: const ValueKey<String>('describe'),
      state: state,
      item: item,
      missing: photo == null || camera ? 'generation data' : 'generation or camera data',
    );
    Widget details(FieldGroup g) => _Section(
      label: g.name,
      child: Column(
        children: [
          for (final f in g.fields) _Field(name: f.key, value: f.value),
        ],
      ),
    );
    // How it was shot goes first, beside the rest where there is room.
    bool shooting(FieldGroup g) => g.name == 'Camera' || g.name == 'Exposure';
    final lead = <Widget>[
      _FileHeader(item: item, info: info),
      NotesBar(state: state, item: item),
      TasteHint(state: state, item: item),
      AudienceRow(state: state, item: item, prompt: info.wholePrompt),
      Wrap(
        spacing: 6,
        runSpacing: 6,
        children: [
          if (info.hasGeneration)
            _Chip(
              label: 'Remix',
              icon: Icons.auto_fix_high,
              tooltip: 'Edit the prompt and send it to a server (R)',
              onTap: () => openRemix(context, state, item),
            ),
          if (!item.isVideo)
            _Chip(
              label: 'Upscale',
              icon: Icons.photo_size_select_large,
              tooltip: 'Make it bigger, on this device (Shift U)',
              onTap: () => openUpscale(context, state, item),
            ),
          _Chip(
            label: 'More like this',
            icon: Icons.image_search,
            tooltip: 'Pictures that look like this one (L)',
            onTap: () => state.findSimilar(item),
          ),
        ],
      ),
      if (photo != null && photo.shot.isNotEmpty) _ShotStrip(values: photo.shot),
      if (photo != null)
        for (final g in photo.groups)
          if (shooting(g)) details(g),
      // Beside a photo's own details, describing it is the lesser thing.
      if (!info.hasGeneration && !camera) describe(),
      if (info.prompt.isNotEmpty)
        _Section(
          label: info.characters.isEmpty ? 'Prompt' : 'Base prompt',
          onMenu: (at) => _promptMenu(at, 'fullprompt', info.prompt, item, match: info.wholePrompt),
          child: _CopyBlock(
            text: info.prompt,
            what: 'prompt',
            semanticsLabel: info.characters.isEmpty ? 'Prompt' : 'Base prompt',
            onMenu: (at) => _promptMenu(at, 'fullprompt', info.prompt, item, match: info.wholePrompt),
          ),
        ),
      // NovelAI V4+: each character's own prompt, and where it stands.
      for (final (i, c) in info.characters.indexed) ...[
        if (c.prompt.isNotEmpty)
          _Section(
            label: c.place.isEmpty ? 'Character ${i + 1}' : 'Character ${i + 1} · ${c.place}',
            child: _CopyBlock(
              text: c.prompt,
              what: 'character prompt',
              semanticsLabel: 'Character ${i + 1} prompt',
            ),
          ),
        if (c.negative.isNotEmpty)
          _Section(
            label: 'Character ${i + 1} negative',
            child: _CopyBlock(
              text: c.negative,
              what: 'character negative prompt',
              semanticsLabel: 'Character ${i + 1} negative prompt',
            ),
          ),
      ],
      if (info.prompt.isNotEmpty && !item.isVideo) PromptCheckView(state: state, item: item, prompt: info.wholePrompt),
      if (info.negative.isNotEmpty)
        _Section(
          label: 'Negative prompt',
          onMenu: (at) => _promptMenu(at, 'fullneg', info.negative, item),
          child: _CopyBlock(
            text: info.negative,
            what: 'negative prompt',
            semanticsLabel: 'Negative prompt',
            onMenu: (at) => _promptMenu(at, 'fullneg', info.negative, item),
          ),
        ),
    ];
    // … and what it was made with.
    final rest = <Widget>[
      if (photo != null) ...[
        for (final g in photo.groups)
          if (!shooting(g)) details(g),
        if (camera) describe(),
        if (photo.tags.isNotEmpty) _TagsSection(key: const ValueKey<String>('all-tags'), groups: photo.tags),
      ],
      if (info.seed.isNotEmpty || info.model.isNotEmpty)
        _Section(
          label: 'Generation',
          child: Column(
            children: [
              if (info.seed.isNotEmpty)
                _Field(
                  name: 'Seed',
                  value: info.seed,
                  mono: true,
                  onMenu: (at) => _offerFilter(
                    at,
                    'Show only images with this seed',
                    exactTerm('seed', info.seed),
                  ),
                ),
              if (info.model.isNotEmpty)
                _Field(
                  name: 'Model',
                  value: info.model,
                  onMenu: (at) => _offerFilter(
                    at,
                    'Show only images made with this model',
                    exactTerm('model', info.model),
                    civitai: (name: info.model, hash: _hashOf(info, info.model), kind: 'checkpoint'),
                  ),
                ),
            ],
          ),
        ),
      if (info.loras.isNotEmpty)
        _Section(
          label: 'LoRAs',
          // Every LoRA listed here, at whatever strength.
          onMenu: (at) => _offerFilter(
            at,
            info.loras.length == 1
                ? 'Show only images using this LoRA'
                : 'Show only images using all ${info.loras.length} of these LoRAs',
            info.loras.map((l) => exactTerm('lora', l.name)).join(' '),
          ),
          action: _SectionAction(
            label: 'Copy as tags',
            onTap: () => copyText(
              context,
              info.loras.map((l) => l.tag).join(' '),
              'LoRA tags',
            ),
          ),
          child: Column(
            children: [
              for (final l in info.loras)
                _Field(
                  name: l.name,
                  value: l.weight == null
                      ? ''
                      : (l.weightClip != null && l.weightClip != l.weight
                            ? '${formatNumber(l.weight!)} / ${formatNumber(l.weightClip!)}'
                            : formatNumber(l.weight!)),
                  copyValue: l.name,
                  what: 'LoRA name',
                  nameIsValue: true,
                  onMenu: (at) => _offerFilter(
                    at,
                    'Show only images using this LoRA',
                    exactTerm('lora', l.name),
                    civitai: (name: l.name, hash: l.hash, kind: 'lora'),
                  ),
                ),
            ],
          ),
        ),
      if (info.models.any((m) => m.name != info.model))
        _Section(
          label: 'Other models',
          child: Column(
            children: [
              for (final m in info.models)
                if (m.name != info.model)
                  _Field(
                    name: GenInfo.kindLabel(m.kind),
                    value: m.name,
                    onMenu: (at) => _offerFilter(
                      at,
                      'Show only images made with this model',
                      exactTerm('model', m.name),
                      civitai: (name: m.name, hash: m.hash, kind: m.kind),
                    ),
                  ),
            ],
          ),
        ),
      if (info.params.isNotEmpty)
        _Section(
          label: 'Settings',
          child: Column(
            children: [
              for (final p in info.params)
                _Field(
                  name: p.key,
                  value: p.value,
                  onMenu: switch (_settingField(p.key)) {
                    final field? => (at) => _offerFilter(
                      at,
                      'Show only images with this setting',
                      exactTerm(field, p.value),
                    ),
                    null => null,
                  },
                ),
            ],
          ),
        ),
      if (info.nodes.isNotEmpty) _WorkflowSection(nodes: info.nodes),
      if (info.raw.isNotEmpty)
        _Section(
          label: 'Raw metadata',
          child: Wrap(
            spacing: 6,
            runSpacing: 6,
            children: [
              for (final r in info.raw)
                _Chip(
                  label: '${r.key} · ${formatBytes(r.value.length)}',
                  tooltip: 'Copy ${r.key} exactly as stored in the file',
                  onTap: () => copyText(context, r.value, r.key),
                ),
            ],
          ),
        ),
    ];

    return ExcludeFocus(
      child: LayoutBuilder(
        builder: (context, box) {
          // Short and wide — the footer of a portrait window — reads better
          // as two columns than as one long scroll.
          final sideBySide =
              rest.isNotEmpty &&
              box.maxWidth >= _twoColumnWidth &&
              box.maxWidth > box.maxHeight;
          return Scrollbar(
            controller: _scroll,
            child: ListView(
              controller: _scroll,
              // A few screens of text at most: build it all, so nothing
              // below the fold is missing when looked for.
              scrollCacheExtent: const ScrollCacheExtent.viewport(8),
              padding: const EdgeInsets.fromLTRB(14, 12, 14, 28),
              children: sideBySide
                  ? [
                      Row(
                        crossAxisAlignment: CrossAxisAlignment.start,
                        children: [
                          Expanded(child: _stack(lead)),
                          const SizedBox(width: 24),
                          Expanded(child: _stack(rest)),
                        ],
                      ),
                    ]
                  : _spaced([...lead, ...rest]),
            ),
          );
        },
      ),
    );
  }

  static Widget _stack(List<Widget> sections) {
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: _spaced(sections),
    );
  }

  static List<Widget> _spaced(List<Widget> sections) {
    return [
      for (final (i, section) in sections.indexed) ...[
        if (i > 0) const SizedBox(height: 18),
        section,
      ],
    ];
  }
}

class _PanelMessage extends StatelessWidget {
  const _PanelMessage(this.text);
  final String text;

  @override
  Widget build(BuildContext context) {
    return Center(
      child: Padding(
        padding: const EdgeInsets.all(28),
        child: Text(
          text,
          textAlign: TextAlign.center,
          style: const TextStyle(
            color: Palette.muted,
            fontSize: 13,
            height: 1.4,
          ),
        ),
      ),
    );
  }
}

class _FileHeader extends StatelessWidget {
  const _FileHeader({required this.item, required this.info});
  final MediaItem item;
  final GenInfo info;

  @override
  Widget build(BuildContext context) {
    final w = info.width > 0 ? info.width : item.width;
    final h = info.height > 0 ? info.height : item.height;
    final facts = [
      if (w > 0 && h > 0) '$w × $h',
      if (item.durationMs > 0) formatDuration(item.durationMs),
      formatBytes(item.size),
      formatDate(item.mtime),
    ].join('  ·  ');
    final source = GenInfo.sourceLabel(info.source);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        _Tappable(
          onTap: () => copyText(context, item.name, 'file name'),
          child: Text(
            item.name,
            style: const TextStyle(
              fontSize: 14,
              fontWeight: FontWeight.w600,
              color: Palette.text,
              height: 1.3,
            ),
          ),
        ),
        const SizedBox(height: 2),
        _Tappable(
          onTap: () => copyText(context, item.path, 'file path'),
          child: Text(
            item.dir,
            style: const TextStyle(
              fontSize: 11.5,
              color: Palette.faint,
              height: 1.3,
            ),
          ),
        ),
        const SizedBox(height: 6),
        Text(facts, style: const TextStyle(fontSize: 12, color: Palette.muted)),
        const SizedBox(height: 10),
        Row(
          children: [
            if (source.isNotEmpty)
              Container(
                padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 3),
                decoration: BoxDecoration(
                  color: Palette.accent.withValues(alpha: 0.14),
                  borderRadius: BorderRadius.circular(4),
                ),
                child: Text(
                  source,
                  style: const TextStyle(
                    fontSize: 11.5,
                    color: Palette.accent,
                    fontWeight: FontWeight.w600,
                  ),
                ),
              ),
            const Spacer(),
            if (info.hasGeneration || info.photo != null)
              _Chip(
                label: 'Copy all',
                tooltip: 'Copy every field as text',
                onTap: () => info.hasGeneration
                    ? copyText(context, info.summary(), 'all generation data')
                    : copyText(context, info.photo!.summary(), 'all photo details'),
              ),
          ],
        ),
      ],
    );
  }
}

class _SectionAction {
  const _SectionAction({required this.label, required this.onTap});
  final String label;
  final VoidCallback onTap;
}

class _Section extends StatelessWidget {
  const _Section({
    required this.label,
    required this.child,
    this.action,
    this.onMenu,
  });
  final String label;
  final Widget child;
  final _SectionAction? action;

  /// Called with where the pointer was when the heading is right-clicked or
  /// pressed and held.
  final ValueChanged<Offset>? onMenu;

  @override
  Widget build(BuildContext context) {
    final menu = onMenu;
    final heading = Text(
      label.toUpperCase(),
      style: const TextStyle(
        fontSize: 10.5,
        letterSpacing: 0.9,
        fontWeight: FontWeight.w600,
        color: Palette.faint,
      ),
    );
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Row(
          children: [
            Expanded(
              child: menu == null
                  ? heading
                  : GestureDetector(
                      behavior: HitTestBehavior.opaque,
                      onSecondaryTapUp: (d) => menu(d.globalPosition),
                      onLongPressStart: (d) => menu(d.globalPosition),
                      // Tall enough to press with a finger.
                      child: Padding(
                        padding: const EdgeInsets.symmetric(vertical: 4),
                        child: heading,
                      ),
                    ),
            ),
            if (action != null)
              _Tappable(
                onTap: action!.onTap,
                child: Text(
                  action!.label,
                  style: const TextStyle(fontSize: 11.5, color: Palette.accent),
                ),
              ),
          ],
        ),
        SizedBox(height: menu == null ? 6 : 2),
        child,
      ],
    );
  }
}

/// Hover/press feedback without Material ink's height requirements.
class _Tappable extends StatelessWidget {
  const _Tappable({
    required this.onTap,
    required this.child,
    this.padding = EdgeInsets.zero,
    this.onMenu,
  });
  final VoidCallback onTap;
  final Widget child;
  final EdgeInsets padding;

  /// Called with where the pointer was on a right click or a long press.
  final ValueChanged<Offset>? onMenu;

  @override
  Widget build(BuildContext context) {
    final menu = onMenu;
    final ink = InkWell(
      onTap: onTap,
      borderRadius: BorderRadius.circular(5),
      hoverColor: Palette.hover,
      child: Padding(padding: padding, child: child),
    );
    return Material(
      type: MaterialType.transparency,
      child: menu == null
          ? ink
          : GestureDetector(
              onSecondaryTapUp: (d) => menu(d.globalPosition),
              onLongPressStart: (d) => menu(d.globalPosition),
              child: ink,
            ),
    );
  }
}

/// A block of text that copies itself when tapped.
class _CopyBlock extends StatelessWidget {
  const _CopyBlock({
    required this.text,
    required this.what,
    required this.semanticsLabel,
    this.onMenu,
  });
  final String text;
  final String what;
  final String semanticsLabel;

  /// Called with where the pointer was on a right click or a long press.
  final ValueChanged<Offset>? onMenu;

  @override
  Widget build(BuildContext context) {
    final menu = onMenu;
    return Semantics(
      label: '$semanticsLabel, tap to copy',
      button: true,
      child: GestureDetector(
        onSecondaryTapUp: menu == null ? null : (d) => menu(d.globalPosition),
        onLongPressStart: menu == null ? null : (d) => menu(d.globalPosition),
        child: Material(
        color: Palette.raised,
        borderRadius: BorderRadius.circular(6),
        child: InkWell(
          onTap: () => copyText(context, text, what),
          borderRadius: BorderRadius.circular(6),
          hoverColor: Palette.hover,
          child: Padding(
            padding: const EdgeInsets.fromLTRB(10, 9, 10, 10),
            child: Text(
              text,
              style: const TextStyle(
                fontSize: 13,
                height: 1.45,
                color: Palette.text,
              ),
            ),
          ),
        ),
      ),
      ),
    );
  }
}

/// A name/value row; tapping copies the value.
class _Field extends StatelessWidget {
  const _Field({
    required this.name,
    required this.value,
    this.copyValue,
    this.what,
    this.mono = false,
    this.nameIsValue = false,
    this.nameWidth = 104,
    this.onMenu,
  });

  final String name;
  final double nameWidth;
  final String value;
  final String? copyValue;
  final String? what;

  /// Called with where the pointer was on a right click or a long press.
  final ValueChanged<Offset>? onMenu;

  /// Fixed-width digits, for long numbers.
  final bool mono;

  /// For rows like LoRAs where the left side is the thing worth copying.
  final bool nameIsValue;

  @override
  Widget build(BuildContext context) {
    final nameStyle = TextStyle(
      fontSize: 12.5,
      height: 1.35,
      color: nameIsValue ? Palette.text : Palette.muted,
    );
    final valueStyle = TextStyle(
      fontSize: 12.5,
      height: 1.35,
      color: nameIsValue ? Palette.muted : Palette.text,
      fontFeatures: mono ? const [FontFeature.tabularFigures()] : null,
    );
    return _Tappable(
      onTap: () =>
          copyText(context, copyValue ?? value, what ?? name.toLowerCase()),
      onMenu: onMenu,
      padding: const EdgeInsets.symmetric(horizontal: 6, vertical: 4),
      child: Row(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          if (nameIsValue)
            Expanded(child: Text(name, style: nameStyle))
          else
            SizedBox(width: nameWidth, child: Text(name, style: nameStyle)),
          const SizedBox(width: 8),
          if (nameIsValue)
            Text(value, style: valueStyle)
          else
            Expanded(child: Text(value, style: valueStyle)),
        ],
      ),
    );
  }
}

class _Chip extends StatelessWidget {
  const _Chip({required this.label, required this.onTap, this.tooltip, this.icon});
  final String label;
  final VoidCallback onTap;
  final String? tooltip;
  final IconData? icon;

  @override
  Widget build(BuildContext context) {
    final chip = Material(
      color: Palette.raised,
      shape: RoundedRectangleBorder(
        borderRadius: BorderRadius.circular(5),
        side: const BorderSide(color: Palette.line),
      ),
      clipBehavior: Clip.antiAlias,
      child: InkWell(
        onTap: onTap,
        hoverColor: Palette.hover,
        child: Padding(
          padding: EdgeInsets.symmetric(horizontal: 9, vertical: icon == null ? 5 : 7),
          child: Row(
            mainAxisSize: MainAxisSize.min,
            children: [
              if (icon != null) ...[
                Icon(icon, size: 15, color: Palette.muted),
                const SizedBox(width: 6),
              ],
              Text(
                label,
                style: const TextStyle(fontSize: 12, color: Palette.text),
              ),
            ],
          ),
        ),
      ),
    );
    return tooltip == null ? chip : Tooltip(message: tooltip!, child: chip);
  }
}

/// A photo's exposure at a glance, as a camera's own display has it:
/// shutter, aperture, ISO and focal length side by side, each copied by a
/// tap.
class _ShotStrip extends StatelessWidget {
  const _ShotStrip({required this.values});
  final List<MapEntry<String, String>> values;

  @override
  Widget build(BuildContext context) {
    return Container(
      key: const ValueKey<String>('photo-shot'),
      decoration: BoxDecoration(color: Palette.raised, borderRadius: BorderRadius.circular(6)),
      padding: const EdgeInsets.all(4),
      child: Row(
        children: [
          for (final v in values)
            Expanded(
              child: _Tappable(
                onTap: () => copyText(context, v.value, v.key.toLowerCase()),
                padding: const EdgeInsets.symmetric(horizontal: 4, vertical: 7),
                child: Column(
                  children: [
                    FittedBox(
                      fit: BoxFit.scaleDown,
                      child: Text(
                        v.value,
                        maxLines: 1,
                        style: const TextStyle(fontSize: 15, fontWeight: FontWeight.w600, color: Palette.text),
                      ),
                    ),
                    const SizedBox(height: 2),
                    FittedBox(
                      fit: BoxFit.scaleDown,
                      child: Text(v.key, maxLines: 1, style: const TextStyle(fontSize: 11, color: Palette.faint)),
                    ),
                  ],
                ),
              ),
            ),
        ],
      ),
    );
  }
}

/// Every tag in a photo, as the file has it, folded away until opened. It
/// stays open from one photo to the next.
class _TagsSection extends StatefulWidget {
  const _TagsSection({super.key, required this.groups});
  final List<FieldGroup> groups;

  @override
  State<_TagsSection> createState() => _TagsSectionState();
}

class _TagsSectionState extends State<_TagsSection> {
  bool _open = false;

  @override
  Widget build(BuildContext context) {
    final count = widget.groups.fold(0, (n, g) => n + g.fields.length);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        _FoldHeading(label: 'All tags  ·  $count', open: _open, onTap: () => setState(() => _open = !_open)),
        if (_open)
          for (final g in widget.groups) ...[
            const SizedBox(height: 10),
            Padding(
              padding: const EdgeInsets.only(left: 6, bottom: 2),
              child: Text(g.name, style: const TextStyle(fontSize: 12, fontWeight: FontWeight.w600, color: Palette.muted)),
            ),
            for (final f in g.fields) _Field(name: f.key, value: f.value, what: f.key, nameWidth: 150),
          ],
      ],
    );
  }
}

/// The heading of a section that opens and closes with a tap.
class _FoldHeading extends StatelessWidget {
  const _FoldHeading({required this.label, required this.open, required this.onTap});
  final String label;
  final bool open;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    return _Tappable(
      onTap: onTap,
      padding: const EdgeInsets.symmetric(vertical: 3),
      child: Row(
        children: [
          Expanded(
            child: Text(
              label.toUpperCase(),
              style: const TextStyle(
                fontSize: 10.5,
                letterSpacing: 0.9,
                fontWeight: FontWeight.w600,
                color: Palette.faint,
              ),
            ),
          ),
          Icon(open ? Icons.expand_less : Icons.expand_more, size: 18, color: Palette.faint),
        ],
      ),
    );
  }
}

/// The whole ComfyUI graph, one collapsible entry per node.
class _WorkflowSection extends StatefulWidget {
  const _WorkflowSection({required this.nodes});
  final List<GraphNode> nodes;

  @override
  State<_WorkflowSection> createState() => _WorkflowSectionState();
}

class _WorkflowSectionState extends State<_WorkflowSection> {
  bool _open = false;
  final Set<String> _expanded = {};

  @override
  Widget build(BuildContext context) {
    final nodes = widget.nodes;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        _FoldHeading(label: 'Workflow  ·  ${nodes.length} nodes', open: _open, onTap: () => setState(() => _open = !_open)),
        if (_open)
          for (final node in nodes) ...[
            const SizedBox(height: 4),
            _Tappable(
              onTap: () => setState(() {
                if (!_expanded.remove(node.id)) _expanded.add(node.id);
              }),
              padding: const EdgeInsets.symmetric(horizontal: 6, vertical: 5),
              child: Row(
                children: [
                  Icon(
                    _expanded.contains(node.id)
                        ? Icons.arrow_drop_down
                        : Icons.arrow_right,
                    size: 18,
                    color: Palette.faint,
                  ),
                  Expanded(
                    child: Text(
                      node.title.isEmpty ? node.type : node.title,
                      overflow: TextOverflow.ellipsis,
                      style: const TextStyle(
                        fontSize: 12.5,
                        color: Palette.text,
                      ),
                    ),
                  ),
                  Text(
                    node.title == node.type || node.title.isEmpty
                        ? '#${node.id}'
                        : '${node.type}  #${node.id}',
                    style: const TextStyle(
                      fontSize: 11,
                      color: Palette.faint,
                    ),
                  ),
                ],
              ),
            ),
            if (_expanded.contains(node.id))
              Padding(
                padding: const EdgeInsets.only(left: 18),
                child: Column(
                  children: [
                    for (final input in node.inputs)
                      _Field(name: input.key, value: input.value),
                  ],
                ),
              ),
          ],
      ],
    );
  }
}

/// What the user's taste, learned from their stars and flags, makes of a
/// picture they have not judged yet: the stars it would likely get, and
/// whether it looks like a keeper or a reject. Nothing until there is a
/// model and content search has looked at the picture.
class TasteHint extends StatefulWidget {
  const TasteHint({super.key, required this.state, required this.item});
  final AppState state;
  final MediaItem item;

  @override
  State<TasteHint> createState() => _TasteHintState();
}

class _TasteHintState extends State<TasteHint> {
  TasteScore? _score;
  String? _for;

  @override
  void initState() {
    super.initState();
    // A new rating anywhere can change the model.
    widget.state.notesTick.addListener(_load);
    _load();
  }

  @override
  void didUpdateWidget(TasteHint old) {
    super.didUpdateWidget(old);
    if (old.item.path != widget.item.path) _load();
  }

  @override
  void dispose() {
    widget.state.notesTick.removeListener(_load);
    super.dispose();
  }

  Future<void> _load() async {
    final path = widget.item.path;
    try {
      final score = await widget.state.tasteScore(widget.item);
      if (!mounted || widget.item.path != path) return;
      setState(() {
        _score = score;
        _for = path;
      });
    } catch (_) {}
  }

  @override
  Widget build(BuildContext context) {
    final item = widget.item;
    final score = _score;
    // Once judged, the user has said; the guess is no longer wanted.
    if (score == null || _for != item.path || item.rating > 0 || item.flag != Flag.none) {
      return const SizedBox.shrink();
    }
    final (verdict, color) = switch (score.verdict) {
      'keep' => (' · looks like a keeper', const Color(0xFF7BC88F)),
      'reject' => (' · looks like a reject', Palette.danger),
      _ => ('', Palette.muted),
    };
    return Padding(
      key: const ValueKey<String>('taste-hint'),
      padding: const EdgeInsets.only(top: 2, bottom: 8),
      child: Tooltip(
        message: score.useful
            ? 'A guess from the pictures you have rated and flagged'
            : 'A guess from the pictures you have rated and flagged; they show no clear pattern yet, so take it lightly',
        child: Row(
          children: [
            const Icon(Icons.auto_awesome_outlined, size: 14, color: Palette.faint),
            const SizedBox(width: 6),
            Flexible(
              child: Text.rich(
                TextSpan(
                  children: [
                    const TextSpan(text: 'Your taste: about '),
                    TextSpan(text: '★ ${score.stars.toStringAsFixed(1)}', style: const TextStyle(color: starColor)),
                    TextSpan(text: verdict, style: TextStyle(color: color)),
                  ],
                ),
                style: const TextStyle(fontSize: 12, color: Palette.muted),
                overflow: TextOverflow.ellipsis,
              ),
            ),
          ],
        ),
      ),
    );
  }
}
