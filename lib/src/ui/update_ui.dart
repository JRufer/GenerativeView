// Showing an update from GitHub, and installing it when asked.

import 'package:flutter/material.dart';

import '../platform.dart';
import '../theme.dart';
import '../updates.dart';
import 'meta_panel.dart' show toast;
import 'sheet.dart';
import 'toast.dart';

/// Where this build stands against the releases on GitHub, with what can be
/// done about it: check, install, restart. Nothing when [updater] is null
/// (a build that can't look).
class UpdateCard extends StatelessWidget {
  const UpdateCard({super.key, required this.updater});
  final Updater? updater;

  @override
  Widget build(BuildContext context) {
    final updater = this.updater;
    if (updater == null || !updater.canCheck) return const SizedBox.shrink();
    return ValueListenableBuilder<UpdateStatus>(
      valueListenable: updater.status,
      builder: (context, status, _) => _UpdateBody(updater: updater, status: status),
    );
  }
}

class _UpdateBody extends StatelessWidget {
  const _UpdateBody({required this.updater, required this.status});
  final Updater updater;
  final UpdateStatus status;

  Future<void> _install(BuildContext context) async {
    final build = status.build;
    if (build == null) return;
    if (await updater.installWay() == InstallWay.page) {
      final opened = await openUrl(build.page.toString());
      if (!opened && context.mounted) toast(context, 'Could not open the release page');
      return;
    }
    await updater.install();
  }

  Future<void> _restart(BuildContext context) async {
    final ok = await updater.restart();
    if (!ok && context.mounted) toast(context, 'Could not start the new build; close and reopen the app');
  }

  @override
  Widget build(BuildContext context) {
    final build = status.build;
    final (String title, String? detail) = switch (status.stage) {
      UpdateStage.idle => ('Updates', 'This is ${updater.currentRelease}.'),
      UpdateStage.checking => ('Checking for updates…', null),
      UpdateStage.upToDate => ('Up to date', '${updater.currentRelease} is the newest build.'),
      UpdateStage.available => ('${build?.title ?? 'A newer build'} is out', 'You have ${updater.currentRelease}.'),
      UpdateStage.downloading => ('Downloading ${build?.title ?? 'the update'}…', '${((status.progress ?? 0) * 100).round()}%'),
      UpdateStage.readyToInstall => ('${build?.title ?? 'The update'} is downloaded', status.message),
      UpdateStage.installed => ('${build?.title ?? 'The update'} is installed', 'Restart to use it. It also starts next time you open the app.'),
      UpdateStage.failed => ('The update did not work', status.message),
    };
    final actions = <Widget>[
      if (build != null && status.stage != UpdateStage.installed)
        TextButton(
          key: const ValueKey<String>('update-notes'),
          onPressed: () => openUrl(build.page.toString()),
          child: const Text('What\'s new'),
        ),
      switch (status.stage) {
        UpdateStage.idle || UpdateStage.upToDate || UpdateStage.checking => OutlinedButton(
          key: const ValueKey<String>('update-check'),
          onPressed: status.stage == UpdateStage.checking ? null : updater.check,
          child: const Text('Check now'),
        ),
        UpdateStage.available => FilledButton(
          key: const ValueKey<String>('update-install'),
          onPressed: () => _install(context),
          child: const Text('Install'),
        ),
        UpdateStage.downloading => OutlinedButton(
          key: const ValueKey<String>('update-cancel'),
          onPressed: updater.cancel,
          child: const Text('Cancel'),
        ),
        UpdateStage.readyToInstall => FilledButton(
          key: const ValueKey<String>('update-install'),
          onPressed: () => _install(context),
          child: const Text('Install'),
        ),
        UpdateStage.installed => FilledButton(
          key: const ValueKey<String>('update-restart'),
          onPressed: () => _restart(context),
          child: const Text('Restart'),
        ),
        UpdateStage.failed => OutlinedButton(
          key: const ValueKey<String>('update-retry'),
          onPressed: build == null ? updater.check : () => _install(context),
          child: const Text('Try again'),
        ),
      },
    ];
    return Container(
      key: const ValueKey<String>('update-card'),
      padding: const EdgeInsets.fromLTRB(14, 12, 10, 10),
      decoration: BoxDecoration(
        color: Palette.raised,
        borderRadius: BorderRadius.circular(10),
        border: Border.all(color: status.stage == UpdateStage.available || status.stage == UpdateStage.installed ? Palette.accent : Palette.line),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            children: [
              Icon(
                status.stage == UpdateStage.failed ? Icons.error_outline : Icons.system_update_alt,
                size: 18,
                color: status.stage == UpdateStage.failed ? Palette.danger : Palette.muted,
              ),
              const SizedBox(width: 8),
              Expanded(
                child: Text(title, style: const TextStyle(fontSize: 14, fontWeight: FontWeight.w500, color: Palette.text)),
              ),
            ],
          ),
          if (detail != null) ...[
            const SizedBox(height: 4),
            Text(detail, style: const TextStyle(fontSize: 12.5, height: 1.4, color: Palette.muted)),
          ],
          if (status.stage == UpdateStage.downloading) ...[
            const SizedBox(height: 8),
            LinearProgressIndicator(value: status.progress),
          ],
          const SizedBox(height: 6),
          Wrap(alignment: WrapAlignment.end, spacing: 8, runSpacing: 4, children: actions),
        ],
      ),
    );
  }
}

const List<String> _months = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'];

String _day(DateTime when) {
  final local = when.toLocal();
  return '${_months[local.month - 1]} ${local.day}';
}

String _megabytes(int bytes) => '${(bytes / (1024 * 1024)).round()} MB';

/// Every build newer than this one, newest first, each with what it changed
/// and a button that downloads and installs it here. Nothing until a check
/// has found some.
class NewBuildsList extends StatelessWidget {
  const NewBuildsList({super.key, required this.updater});
  final Updater? updater;

  @override
  Widget build(BuildContext context) {
    final updater = this.updater;
    if (updater == null || !updater.canCheck) return const SizedBox.shrink();
    return ValueListenableBuilder<UpdateStatus>(
      valueListenable: updater.status,
      builder: (context, status, _) {
        if (status.builds.isEmpty) return const SizedBox.shrink();
        return Column(
          key: const ValueKey<String>('update-builds'),
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            Padding(
              padding: const EdgeInsets.only(top: 14, bottom: 2),
              child: Text(
                status.builds.length == 1 ? '1 new build' : '${status.builds.length} new builds',
                style: const TextStyle(fontSize: 12, fontWeight: FontWeight.w600, letterSpacing: 0.4, color: Palette.muted),
              ),
            ),
            for (final (index, build) in status.builds.indexed)
              _BuildRow(updater: updater, status: status, item: build, newest: index == 0),
          ],
        );
      },
    );
  }
}

class _BuildRow extends StatelessWidget {
  const _BuildRow({required this.updater, required this.status, required this.item, required this.newest});
  final Updater updater;
  final UpdateStatus status;
  final AvailableBuild item;
  final bool newest;

  /// The most changes listed before the rest are left to the release page.
  static const int _shown = 4;

  Future<void> _install(BuildContext context, InstallWay way) async {
    if (way == InstallWay.page) {
      final opened = await openUrl(item.page.toString());
      if (!opened && context.mounted) toast(context, 'Could not open the release page');
      return;
    }
    await updater.install(item);
  }

  @override
  Widget build(BuildContext context) {
    final (way, asset) = updater.plan(item);
    final active = status.build?.tag == item.tag;
    // One at a time: while a build is coming down, or is in place waiting
    // for a restart, the others wait.
    final busy = status.stage == UpdateStage.downloading || status.stage == UpdateStage.installed;
    final String? state = !active
        ? null
        : switch (status.stage) {
            UpdateStage.downloading => 'Downloading ${((status.progress ?? 0) * 100).round()}%',
            UpdateStage.installed => 'Installed, restart to use it',
            UpdateStage.readyToInstall => 'Downloaded',
            _ => null,
          };
    final published = item.published;
    return Container(
      key: ValueKey<String>('update-build-${item.number}'),
      decoration: const BoxDecoration(border: Border(bottom: BorderSide(color: Palette.line))),
      padding: const EdgeInsets.symmetric(vertical: 10),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            children: [
              Flexible(
                child: Text(item.title, style: const TextStyle(fontSize: 13.5, fontWeight: FontWeight.w500, color: Palette.text)),
              ),
              if (newest) ...[
                const SizedBox(width: 8),
                Container(
                  padding: const EdgeInsets.symmetric(horizontal: 6, vertical: 1),
                  decoration: BoxDecoration(border: Border.all(color: Palette.accent), borderRadius: BorderRadius.circular(8)),
                  child: const Text('Newest', style: TextStyle(fontSize: 11, color: Palette.accent)),
                ),
              ],
              const Spacer(),
              Text(
                [if (published != null) _day(published), if (asset != null) _megabytes(asset.size)].join(' · '),
                style: const TextStyle(fontSize: 12, color: Palette.muted),
              ),
            ],
          ),
          for (final change in item.changes.take(_shown))
            Padding(
              padding: const EdgeInsets.only(top: 4),
              child: Row(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  const Text('•  ', style: TextStyle(fontSize: 12.5, height: 1.35, color: Palette.faint)),
                  Expanded(
                    child: Text(change, style: const TextStyle(fontSize: 12.5, height: 1.35, color: Palette.muted)),
                  ),
                ],
              ),
            ),
          if (item.changes.length > _shown)
            Padding(
              padding: const EdgeInsets.only(top: 4),
              child: Text('and ${item.changes.length - _shown} more', style: const TextStyle(fontSize: 12.5, color: Palette.faint)),
            ),
          const SizedBox(height: 4),
          Row(
            children: [
              if (state != null)
                Expanded(
                  child: Text(state, style: const TextStyle(fontSize: 12.5, color: Palette.accent)),
                )
              else
                const Spacer(),
              TextButton(
                onPressed: () => openUrl(item.page.toString()),
                child: const Text('What\'s new'),
              ),
              const SizedBox(width: 8),
              OutlinedButton(
                key: ValueKey<String>('update-build-install-${item.number}'),
                onPressed: busy ? null : () => _install(context, way),
                child: Text(way == InstallWay.page ? 'Open page' : 'Install'),
              ),
            ],
          ),
        ],
      ),
    );
  }
}

/// Where this build stands, then the newer builds to pick from: what
/// Settings > Updates and the update panel both show.
class UpdatesView extends StatelessWidget {
  const UpdatesView({super.key, required this.updater});
  final Updater? updater;

  @override
  Widget build(BuildContext context) => Column(
    crossAxisAlignment: CrossAxisAlignment.stretch,
    mainAxisSize: MainAxisSize.min,
    children: [
      UpdateCard(updater: updater),
      NewBuildsList(updater: updater),
    ],
  );
}

/// The update on its own, from the toast that says one is out.
Future<void> showUpdatePanel(BuildContext context) => showPanel<void>(
  context,
  title: 'Update',
  icon: Icons.system_update_alt,
  width: 480,
  builder: (context) => ConstrainedBox(
    constraints: BoxConstraints(maxHeight: MediaQuery.sizeOf(context).height * 0.7),
    child: SingleChildScrollView(
      padding: const EdgeInsets.fromLTRB(18, 4, 18, 18),
      child: UpdatesView(updater: appUpdater),
    ),
  ),
);

/// Says once, at the foot of the window, when a newer build turns up, with
/// a way to it. Each build is announced only once a run.
class UpdateAnnouncer {
  UpdateAnnouncer(this.updater, this.navigator);
  final Updater updater;
  final GlobalKey<NavigatorState> navigator;
  final Set<String> _told = {};

  void attach() => updater.status.addListener(_changed);
  void detach() => updater.status.removeListener(_changed);

  void _changed() {
    final status = updater.status.value;
    final build = status.build;
    if (status.stage != UpdateStage.available || build == null || !_told.add(build.tag)) return;
    final context = navigator.currentContext;
    final messenger = context == null ? null : ScaffoldMessenger.maybeOf(context);
    if (messenger == null) return;
    messenger.showSnackBar(
      toastBar(
        messenger,
        '${build.title} of GenerativeView is out',
        duration: const Duration(seconds: 10),
        action: SnackBarAction(
          label: 'Update',
          onPressed: () {
            final at = navigator.currentContext;
            if (at != null) showUpdatePanel(at);
          },
        ),
      ),
    );
  }
}
