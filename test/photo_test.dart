// The metadata panel for pictures no generator made, against the real core:
// a camera photo's exposure, camera, caption, place and tags, and a picture
// with nothing in it. Screenshots at the sizes of a Galaxy Z Fold 8 (closed
// and open) and a Galaxy Tab S10 Ultra, when GV_SCREENSHOT_DIR is set.

import 'dart:io';

import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:generativeview/main.dart';
import 'package:generativeview/src/app_state.dart';
import 'package:generativeview/src/core/native_core.dart';
import 'package:generativeview/src/core/thumb_cache.dart';
import 'package:generativeview/src/ui/meta_panel.dart' show MetaPanel;

import 'support.dart';

void main() {
  late Directory scratch;
  late Directory library;
  late NativeCore core;
  final boundary = GlobalKey();

  setUpAll(() async {
    await loadAppFonts();
    scratch = Directory.systemTemp.createTempSync('gv-photo-');
    library = Directory('${scratch.path}/library')..createSync();
    File('core/tests/fixtures/photo.jpg').copySync('${library.path}/photo.jpg');
    File('${library.path}/plain.png').writeAsBytesSync(pngWithText(320, 200, 5, const {}));
    File('${library.path}/made.png').writeAsBytesSync(
      pngWithText(320, 320, 9, {'prompt': comfyGraph(prompt: 'a red fox in the snow', seed: 7)}),
    );
    core = NativeCore.start(dataDir: '${scratch.path}/data', cacheDir: '${scratch.path}/cache', libraryPath: coreLibraryPath());
  });

  tearDownAll(() {
    try {
      scratch.deleteSync(recursive: true);
    } catch (_) {}
  });

  for (final (name, size) in const [
    ('fold-closed', Size(476, 752)),
    ('fold-open', Size(932, 696)),
    ('tab', Size(1480, 924)),
  ]) {
    testWidgets('a photo shows its camera data, on the $name', (tester) async {
      tester.view.physicalSize = size;
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      tester.platformDispatcher.accessibilityFeaturesTestValue = const FakeAccessibilityFeatures(disableAnimations: true);
      addTearDown(tester.platformDispatcher.clearAccessibilityFeaturesTestValue);
      final copied = captureClipboard(tester);
      final state = AppState(core: core, thumbs: ThumbCache(core, maxBytes: 64 << 20));
      await tester.pumpWidget(RepaintBoundary(key: boundary, child: GenerativeViewApp(state: state)));
      var done = false;
      state.restore(initialFolder: library.path).whenComplete(() => done = true);
      await pumpUntil(tester, () => done, what: 'the folder to open');
      if (state.leftOpen && state.narrowLayout) state.toggleLeft();
      await pumpUntil(tester, () => state.items.length == 3, what: 'every picture to be listed');
      if (!state.rightOpen) state.toggleRight();

      Finder inPanel(Object what) => find.descendant(
        of: find.byType(MetaPanel),
        matching: what is Key ? find.byKey(what, skipOffstage: false) : find.text(what as String, skipOffstage: false),
        skipOffstage: false,
      );
      Future<void> select(String name) async {
        for (var i = 0; i < state.items.length; i++) {
          if (state.items[i].name == name) state.select(i);
        }
        await pumpUntil(tester, () => inPanel(name).evaluate().isNotEmpty, what: '$name in the panel');
        await settle(tester);
      }

      Future<void> tapIn(Object what) async {
        await tester.ensureVisible(inPanel(what));
        await tester.pump();
        await tester.tap(inPanel(what));
        await tester.pump();
      }

      await select('photo.jpg');
      for (final text in ['1/250 s', 'f/2.8', '400', '50 mm']) {
        expect(
          find.descendant(of: inPanel(const ValueKey('photo-shot')), matching: find.text(text, skipOffstage: false), skipOffstage: false),
          findsOneWidget,
          reason: text,
        );
      }
      for (final text in ['Halden M50', 'Halden 24-70mm F2.8 S', 'Aperture priority', 'Last light', 'Queenstown, New Zealand', '960 × 640 (0.61 MP)']) {
        expect(inPanel(text), findsOneWidget, reason: text);
      }
      expect(inPanel('Remix'), findsNothing);
      await screenshot(tester, boundary, 'photo-$name');

      await tapIn('1/250 s');
      expect(copied.last, '1/250 s');
      await tapIn('-45.031217, 168.662533');
      expect(copied.last, '-45.031217, 168.662533');
      await tapIn('Copy all');
      expect(copied.last, startsWith('Shutter: 1/250 s\nAperture: f/2.8'));
      expect(copied.last, contains('Lens: Halden 24-70mm F2.8 S'));
      await tester.pump(const Duration(seconds: 2)); // let the toast go
      await settle(tester);

      // Every tag, folded away until asked for.
      expect(inPanel('LensModel'), findsNothing);
      await tapIn(const ValueKey('all-tags'));
      expect(inPanel('LensModel'), findsOneWidget);
      expect(inPanel('EXIF: GPS'), findsOneWidget);
      expect(inPanel('XMP'), findsOneWidget);
      await tester.ensureVisible(inPanel('FNumber'));
      await settle(tester);
      await screenshot(tester, boundary, 'photo-tags-$name');

      // Nothing from a camera: the file itself, and that there is no more.
      await select('plain.png');
      expect(inPanel(const ValueKey('photo-shot')), findsNothing);
      expect(inPanel(const ValueKey('all-tags')), findsNothing);
      expect(inPanel('No generation or camera data found in this file.'), findsOneWidget);
      expect(inPanel('320 × 200 (0.06 MP)'), findsOneWidget);
      await screenshot(tester, boundary, 'photo-plain-$name');

      // A generated picture is as it was.
      await select('made.png');
      expect(inPanel('a red fox in the snow'), findsOneWidget);
      expect(inPanel('Color profile'), findsNothing);

      await tester.pumpWidget(const SizedBox());
      state.dispose();
      await tester.pump(const Duration(seconds: 5));
    });
  }
}
