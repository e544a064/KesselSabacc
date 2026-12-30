package com.kesselsabacc.game;

import android.os.Process;

import com.google.androidgamesdk.GameActivity;

public final class KesselActivity extends GameActivity {
	@Override
	protected void onDestroy() {
		if (isFinishing()) {
			Process.killProcess(Process.myPid());
			return;
		}
		super.onDestroy();
	}
}
