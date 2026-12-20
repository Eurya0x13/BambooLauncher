package com.eurya0x13.bamboo.launcher;

import android.app.PendingIntent;
import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.content.pm.ApplicationInfo;
import android.content.pm.PackageInfo;
import android.content.pm.PackageInstaller;
import android.content.pm.PackageManager;
import android.content.pm.Signature;
import android.net.Uri;
import android.os.Build;
import android.provider.Settings;
import android.util.Log;
import android.widget.Toast;

import java.io.File;
import java.io.FileInputStream;
import java.io.OutputStream;
import java.nio.file.Files;

public final class UpdateInstaller extends BroadcastReceiver {
    static final int FAILED = 0, SUBMITTED = 1, SETTINGS = 2, REJECTED = 3;
    private static final String TAG = "BambooUpdate";

    private static File pending(Context context) {
        return new File(context.getFilesDir(), "launcher-updates/pending.apk");
    }

    @SuppressWarnings("deprecation")
    private static UpdatePolicy.Package describe(PackageInfo info) {
        if (info == null || info.applicationInfo == null
                || info.applicationInfo.minSdkVersion > Build.VERSION.SDK_INT) return null;

        Signature[] signers = info.signingInfo != null
                ? info.signingInfo.getApkContentsSigners() : info.signatures;
        if (signers == null || signers.length != 1) return null;

        return new UpdatePolicy.Package(info.packageName,
                info.versionName, info.getLongVersionCode(),
                (info.applicationInfo.flags & ApplicationInfo.FLAG_DEBUGGABLE) != 0,
                signers[0].toByteArray());
    }

    // Called on a GPUI worker only after the user presses Install.
    static int install(LauncherActivity activity, String version, String hash) {
        if (!activity.canInstallNow()) return FAILED;
        try {
            PackageManager pm = activity.getPackageManager();
            String name = activity.getPackageName();
            File root = activity.getFilesDir().getCanonicalFile();
            File expected = new File(root, "launcher-updates/pending.apk");
            File file = pending(activity);
            long size = file.length();

            if (!file.isFile() || !file.getCanonicalFile().equals(expected)
                    || Files.isSymbolicLink(file.toPath())
                    || Files.isSymbolicLink(file.getParentFile().toPath())
                    || size <= 0 || size > UpdatePolicy.LIMIT) return REJECTED;

            @SuppressWarnings("deprecation")
            int flags = PackageManager.GET_SIGNING_CERTIFICATES | PackageManager.GET_SIGNATURES;
            if (!UpdatePolicy.accepts(describe(pm.getPackageInfo(name, flags)),
                    describe(pm.getPackageArchiveInfo(file.getPath(), flags)), version))
                return REJECTED;

            if (!pm.canRequestPackageInstalls()) {
                if (!activity.canInstallNow()) return FAILED;

                activity.startActivity(new Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES,
                        Uri.fromParts("package", name, null)));
                return SETTINGS;
            }

            PackageInstaller installer = pm.getPackageInstaller();
            PackageInstaller.SessionParams params = new PackageInstaller.SessionParams(
                    PackageInstaller.SessionParams.MODE_FULL_INSTALL);
            params.setAppPackageName(name);
            params.setSize(size);

            if (Build.VERSION.SDK_INT >= 31) {
                params.setRequireUserAction(PackageInstaller.SessionParams.USER_ACTION_REQUIRED);
            }

            int id = installer.createSession(params);
            boolean submitted = false;
            try (PackageInstaller.Session session = installer.openSession(id)) {
                try (FileInputStream in = new FileInputStream(file);
                     OutputStream out = session.openWrite("base.apk", 0, size)) {
                    if (!UpdatePolicy.copy(in, out, size, hash)) return REJECTED;
                    session.fsync(out);
                }
                if (!activity.canInstallNow()) return FAILED;

                // PackageInstaller fills in the status and confirmation intent.
                Intent result = new Intent(activity, UpdateInstaller.class).putExtra("session", id);
                int options = PendingIntent.FLAG_UPDATE_CURRENT;
                if (Build.VERSION.SDK_INT >= 31) options |= PendingIntent.FLAG_MUTABLE;

                PendingIntent callback = PendingIntent.getBroadcast(activity, id, result, options);
                session.commit(callback.getIntentSender());
                submitted = true;

                return SUBMITTED;
            } finally {
                if (!submitted) installer.abandonSession(id);
            }
        } catch (Exception error) {
            Log.w(TAG, "Could not prepare update", error);
            return FAILED;
        }
    }

    @Override
    public void onReceive(Context context, Intent result) {
        int id = result.getIntExtra("session", -1);
        if (id < 0 || result.getIntExtra(PackageInstaller.EXTRA_SESSION_ID, -1) != id) return;

        int status = result.getIntExtra(PackageInstaller.EXTRA_STATUS,
                PackageInstaller.STATUS_FAILURE);

        if (status == PackageInstaller.STATUS_PENDING_USER_ACTION) {
            Intent confirm = result.getParcelableExtra(Intent.EXTRA_INTENT);
            try {
                if (confirm != null) {
                    context.startActivity(confirm.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK));
                    return;
                }
            } catch (RuntimeException error) {
                Log.w(TAG, "Could not show install confirmation", error);
            }

            try {
                context.getPackageManager().getPackageInstaller().abandonSession(id);
            } catch (RuntimeException ignored) { /* Session already closed. */ }
        } else if (status == PackageInstaller.STATUS_SUCCESS) {
            pending(context).delete();
            return;
        } else if (status == PackageInstaller.STATUS_FAILURE_ABORTED) {
            return;
        }

        Toast.makeText(context, R.string.update_install_failed, Toast.LENGTH_LONG).show();
    }
}
