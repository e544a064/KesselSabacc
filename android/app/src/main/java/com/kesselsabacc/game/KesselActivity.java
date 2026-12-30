package com.kesselsabacc.game;

import android.content.Intent;
import android.os.Process;

import com.google.androidgamesdk.GameActivity;

public final class KesselActivity extends GameActivity {
	@Override
	protected void onActivityResult(int requestCode, int resultCode, Intent data) {
		super.onActivityResult(requestCode, resultCode, data);
		PlatformBridge.onScanActivityResult(requestCode, resultCode, data);
	}

	@Override
	protected void onDestroy() {
		if (isFinishing()) {
			Process.killProcess(Process.myPid());
			return;
		}
		super.onDestroy();
	}
}
