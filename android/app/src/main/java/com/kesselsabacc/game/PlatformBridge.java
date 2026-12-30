package com.kesselsabacc.game;

import android.app.Activity;
import android.app.AlertDialog;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.Context;
import android.content.Intent;
import android.graphics.Insets;
import android.net.Uri;
import android.os.Build;
import android.view.View;
import android.view.WindowInsets;
import android.widget.Toast;
import android.window.BackEvent;
import android.window.OnBackAnimationCallback;
import android.window.OnBackInvokedCallback;
import android.window.OnBackInvokedDispatcher;

import androidx.core.content.FileProvider;

import java.io.File;
import java.io.FileOutputStream;

public final class PlatformBridge {
	private static final int QR_SCAN_REQUEST = 4192;
	private static final Object SCAN_LOCK = new Object();
	private static int scanStatus = 0;
	private static String scanText = "";
	private static volatile int[] cachedInsets = new int[] { 0, 0, 0, 0 };
	private static final Object BACK_LOCK = new Object();
	private static int backSequence = 0;
	private static int backPhase = 0;
	private static float backProgress = 0.0f;
	private static int backContext = 0;
	private static boolean backEnabled = false;
	private static OnBackInvokedCallback backCallback = null;

	private PlatformBridge() {
	}

	public static void showFatalError(final Activity activity, final String title, final String message) {
		activity.runOnUiThread(new Runnable() {
			@Override
			public void run() {
				new AlertDialog.Builder(activity)
				.setTitle(title)
				.setMessage(message)
				.setPositiveButton("Close", null)
				.show();
			}
		});
	}

	public static void installInsetsListener(final Activity activity) {
		activity.runOnUiThread(new Runnable() {
			@Override
			public void run() {
				final View decor = activity.getWindow().getDecorView();
				decor.setOnApplyWindowInsetsListener(new View.OnApplyWindowInsetsListener() {
					@Override
					public WindowInsets onApplyWindowInsets(View view, WindowInsets windowInsets) {
						int left = 0;
						int top = 0;
						int right = 0;
						int bottom = 0;
						if (Build.VERSION.SDK_INT >= 30) {
							Insets insets = windowInsets.getInsets(
								WindowInsets.Type.systemBars()
								| WindowInsets.Type.displayCutout()
								| WindowInsets.Type.ime()
							);
							left = insets.left;
							top = insets.top;
							right = insets.right;
							bottom = insets.bottom;
						} else {
							left = windowInsets.getSystemWindowInsetLeft();
							top = windowInsets.getSystemWindowInsetTop();
							right = windowInsets.getSystemWindowInsetRight();
							bottom = windowInsets.getSystemWindowInsetBottom();
						}
						cachedInsets = new int[] { left, top, right, bottom };
						return windowInsets;
					}
				});
				decor.requestApplyInsets();
			}
		});
	}

	public static int[] windowInsets() {
		return cachedInsets;
	}

	public static void setClipboard(final Activity activity, final String text) {
		activity.runOnUiThread(new Runnable() {
			@Override
			public void run() {
				ClipboardManager manager = (ClipboardManager) activity.getSystemService(Context.CLIPBOARD_SERVICE);
				if (manager != null) {
					manager.setPrimaryClip(ClipData.newPlainText("Kessel Sabacc", text));
				}
			}
		});
	}

	public static void shareInvite(final Activity activity, final String invite, final byte[] png) {
		activity.runOnUiThread(new Runnable() {
			@Override
			public void run() {
				try {
					File directory = new File(activity.getCacheDir(), "shared");
					if (!directory.isDirectory() && !directory.mkdirs()) {
						throw new java.io.IOException("Could not create share folder");
					}
					File file = new File(directory, "kessel-invite.png");
					try (FileOutputStream out = new FileOutputStream(file)) {
						out.write(png);
					}
					Uri uri = FileProvider.getUriForFile(
						activity,
						activity.getPackageName() + ".fileprovider",
						file
					);
					Intent send = new Intent(Intent.ACTION_SEND);
					send.setType("image/png");
					send.putExtra(Intent.EXTRA_STREAM, uri);
					send.putExtra(Intent.EXTRA_SUBJECT, "Kessel Sabacc invite");
					send.putExtra(Intent.EXTRA_TEXT, "Join my Kessel Sabacc table: " + invite);
					send.setClipData(ClipData.newUri(activity.getContentResolver(), "Kessel Sabacc invite", uri));
					send.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION);
					activity.startActivity(Intent.createChooser(send, "Share Kessel Sabacc invite"));
				} catch (Exception ex) {
					showToast(activity, "Could not share the invite.");
				}
			}
		});
	}

	public static void startQrScan(final Activity activity) {
		synchronized (SCAN_LOCK) {
			scanStatus = 0;
			scanText = "";
		}
		activity.runOnUiThread(new Runnable() {
			@Override
			public void run() {
				try {
					Intent intent = new Intent(activity, QrScanActivity.class);
					activity.startActivityForResult(intent, QR_SCAN_REQUEST);
				} catch (RuntimeException ex) {
					synchronized (SCAN_LOCK) {
						scanStatus = 3;
						scanText = "Could not open the camera: " + messageOf(ex);
					}
				}
			}
		});
	}

	public static void onScanActivityResult(int requestCode, int resultCode, Intent data) {
		if (requestCode != QR_SCAN_REQUEST) {
			return;
		}
		synchronized (SCAN_LOCK) {
			if (resultCode == Activity.RESULT_OK && data != null) {
				String result = data.getStringExtra(QrScanActivity.EXTRA_RESULT);
				if (result != null) {
					scanStatus = 1;
					scanText = result;
					return;
				}
				String error = data.getStringExtra(QrScanActivity.EXTRA_ERROR);
				scanStatus = 3;
				scanText = error != null ? error : "QR scan failed.";
			} else {
				scanStatus = 2;
				scanText = "";
			}
		}
	}

	public static String takeQrScanResult() {
		synchronized (SCAN_LOCK) {
			if (scanStatus == 0) {
				return null;
			}
			String payload = scanStatus + "\n" + scanText;
			scanStatus = 0;
			scanText = "";
			return payload;
		}
	}

	private static String messageOf(Throwable throwable) {
		String message = throwable.getMessage();
		return message == null || message.isEmpty() ? "unknown error" : message;
	}

	private static void showToast(final Activity activity, final String message) {
		activity.runOnUiThread(new Runnable() {
			@Override
			public void run() {
				Toast.makeText(activity, message, Toast.LENGTH_SHORT).show();
			}
		});
	}

	public static void configureBack(final Activity activity, final int contextIndex, final boolean enabled) {
		activity.runOnUiThread(new Runnable() {
			@Override
			public void run() {
				synchronized (BACK_LOCK) {
					backContext = contextIndex;
					if (backEnabled == enabled && (backCallback != null) == enabled) {
						return;
					}
					if (Build.VERSION.SDK_INT >= 33 && backCallback != null) {
						try {
							activity.getOnBackInvokedDispatcher()
								.unregisterOnBackInvokedCallback(backCallback);
						} catch (RuntimeException ignored) {
						}
					}
					backCallback = null;
					backEnabled = enabled;
					if (!enabled || Build.VERSION.SDK_INT < 33) {
						return;
					}
					OnBackInvokedCallback callback;
					if (Build.VERSION.SDK_INT >= 34) {
						callback = new OnBackAnimationCallback() {
							@Override
							public void onBackStarted(BackEvent event) {
								synchronized (BACK_LOCK) {
									backSequence++;
									backPhase = 1;
									backProgress = event.getProgress();
								}
							}

							@Override
							public void onBackProgressed(BackEvent event) {
								synchronized (BACK_LOCK) {
									backPhase = 1;
									backProgress = event.getProgress();
								}
							}

							@Override
							public void onBackCancelled() {
								synchronized (BACK_LOCK) {
									backSequence++;
									backPhase = 3;
									backProgress = 0.0f;
								}
							}

							@Override
							public void onBackInvoked() {
								synchronized (BACK_LOCK) {
									backSequence++;
									backPhase = 2;
									backProgress = 1.0f;
								}
							}
						};
					} else {
						callback = new OnBackInvokedCallback() {
							@Override
							public void onBackInvoked() {
								synchronized (BACK_LOCK) {
									backSequence++;
									backPhase = 2;
									backProgress = 1.0f;
								}
							}
						};
					}
					activity.getOnBackInvokedDispatcher()
						.registerOnBackInvokedCallback(
							OnBackInvokedDispatcher.PRIORITY_DEFAULT,
							callback
						);
					backCallback = callback;
				}
			}
		});
	}

	public static String backGestureState() {
		synchronized (BACK_LOCK) {
			return backSequence + " " + backPhase + " " + backProgress + " " + backContext;
		}
	}

	public static void moveTaskToBack(final Activity activity) {
		activity.runOnUiThread(new Runnable() {
			@Override
			public void run() {
				activity.moveTaskToBack(true);
			}
		});
	}

	public static String getClipboard(Activity activity) {
		ClipboardManager manager = (ClipboardManager) activity.getSystemService(Context.CLIPBOARD_SERVICE);
		if (manager == null || !manager.hasPrimaryClip()) {
			return null;
		}
		ClipData clip = manager.getPrimaryClip();
		if (clip == null || clip.getItemCount() == 0) {
			return null;
		}
		CharSequence text = clip.getItemAt(0).coerceToText(activity);
		return text == null ? null : text.toString();
	}
}
