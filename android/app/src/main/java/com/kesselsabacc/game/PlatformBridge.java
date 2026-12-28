package com.kesselsabacc.game;

import android.app.Activity;
import android.app.AlertDialog;
import android.graphics.Insets;
import android.os.Build;
import android.view.View;
import android.view.WindowInsets;

public final class PlatformBridge {
	private static volatile int[] cachedInsets = new int[] { 0, 0, 0, 0 };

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
}
