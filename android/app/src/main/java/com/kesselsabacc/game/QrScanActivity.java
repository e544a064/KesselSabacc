package com.kesselsabacc.game;

import android.Manifest;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.graphics.Color;
import android.os.Bundle;
import android.util.Log;
import android.util.Size;
import android.view.Gravity;
import android.view.ViewGroup;
import android.widget.Button;
import android.widget.FrameLayout;
import android.widget.LinearLayout;
import android.widget.TextView;

import androidx.appcompat.app.AppCompatActivity;
import androidx.camera.core.CameraSelector;
import androidx.camera.core.ImageAnalysis;
import androidx.camera.core.ImageProxy;
import androidx.camera.core.Preview;
import androidx.camera.core.resolutionselector.ResolutionSelector;
import androidx.camera.core.resolutionselector.ResolutionStrategy;
import androidx.camera.lifecycle.ProcessCameraProvider;
import androidx.camera.view.PreviewView;
import androidx.core.app.ActivityCompat;
import androidx.core.content.ContextCompat;
import androidx.core.graphics.Insets;
import androidx.core.view.ViewCompat;
import androidx.core.view.WindowInsetsCompat;

import com.google.common.util.concurrent.ListenableFuture;
import com.google.zxing.BarcodeFormat;
import com.google.zxing.BinaryBitmap;
import com.google.zxing.DecodeHintType;
import com.google.zxing.PlanarYUVLuminanceSource;
import com.google.zxing.ReaderException;
import com.google.zxing.Result;
import com.google.zxing.common.HybridBinarizer;
import com.google.zxing.qrcode.QRCodeReader;

import java.nio.ByteBuffer;
import java.util.Collections;
import java.util.EnumMap;
import java.util.Map;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import java.util.concurrent.atomic.AtomicBoolean;

public final class QrScanActivity extends AppCompatActivity {
	public static final String EXTRA_RESULT = "com.kesselsabacc.game.QR_RESULT";
	public static final String EXTRA_ERROR = "com.kesselsabacc.game.QR_ERROR";
	private static final String TAG = "KesselQrScan";
	private static final int REQUEST_CAMERA = 1;

	private final AtomicBoolean finished = new AtomicBoolean(false);
	private final ExecutorService analysisExecutor = Executors.newSingleThreadExecutor();
	private final QRCodeReader qrReader = new QRCodeReader();
	private PreviewView previewView;
	private ProcessCameraProvider cameraProvider;

	@Override
	protected void onCreate(Bundle savedInstanceState) {
		super.onCreate(savedInstanceState);
		previewView = new PreviewView(this);
		FrameLayout root = new FrameLayout(this);
		root.setBackgroundColor(Color.BLACK);
		root.addView(
			previewView,
			new FrameLayout.LayoutParams(
				ViewGroup.LayoutParams.MATCH_PARENT,
				ViewGroup.LayoutParams.MATCH_PARENT
			)
		);

		LinearLayout overlay = new LinearLayout(this);
		overlay.setOrientation(LinearLayout.VERTICAL);
		overlay.setGravity(Gravity.CENTER_HORIZONTAL);
		overlay.setBackgroundColor(0x66000000);
		overlay.setPadding(dp(24), dp(18), dp(24), dp(18));

		TextView hint = new TextView(this);
		hint.setText("Point the camera at the host's QR code");
		hint.setTextColor(Color.WHITE);
		hint.setTextSize(16);
		hint.setGravity(Gravity.CENTER);
		overlay.addView(hint);

		Button cancel = new Button(this);
		cancel.setText("Cancel");
		cancel.setOnClickListener(view -> cancelScan());
		LinearLayout.LayoutParams cancelParams = new LinearLayout.LayoutParams(
			ViewGroup.LayoutParams.MATCH_PARENT,
			ViewGroup.LayoutParams.WRAP_CONTENT
		);
		cancelParams.topMargin = dp(12);
		overlay.addView(cancel, cancelParams);

		FrameLayout.LayoutParams overlayParams = new FrameLayout.LayoutParams(
			ViewGroup.LayoutParams.MATCH_PARENT,
			ViewGroup.LayoutParams.WRAP_CONTENT,
			Gravity.BOTTOM
		);
		root.addView(overlay, overlayParams);
		setContentView(root);
		ViewCompat.setOnApplyWindowInsetsListener(root, (view, insets) -> {
			Insets bars = insets.getInsets(WindowInsetsCompat.Type.systemBars());
			view.setPadding(0, bars.top, 0, bars.bottom);
			return insets;
		});

		if (
			ContextCompat.checkSelfPermission(this, Manifest.permission.CAMERA)
			== PackageManager.PERMISSION_GRANTED
		) {
			startCamera();
		} else {
			ActivityCompat.requestPermissions(
				this,
				new String[] { Manifest.permission.CAMERA },
				REQUEST_CAMERA
			);
		}
	}

	@Override
	public void onRequestPermissionsResult(
		int requestCode,
		String[] permissions,
		int[] grantResults
	) {
		super.onRequestPermissionsResult(requestCode, permissions, grantResults);
		if (requestCode != REQUEST_CAMERA) {
			return;
		}
		if (grantResults.length > 0 && grantResults[0] == PackageManager.PERMISSION_GRANTED) {
			startCamera();
		} else {
			finishWithError("Camera permission is needed to scan the QR code.");
		}
	}

	private void startCamera() {
		final ListenableFuture<ProcessCameraProvider> future =
			ProcessCameraProvider.getInstance(this);
		future.addListener(() -> {
			if (finished.get()) {
				return;
			}
			try {
				ProcessCameraProvider provider = future.get();
				cameraProvider = provider;
				Preview preview = new Preview.Builder().build();
				preview.setSurfaceProvider(previewView.getSurfaceProvider());
				ResolutionSelector selector = new ResolutionSelector.Builder()
				.setResolutionStrategy(
					new ResolutionStrategy(
						new Size(1280, 960),
						ResolutionStrategy.FALLBACK_RULE_CLOSEST_HIGHER_THEN_LOWER
					)
				)
				.build();
				ImageAnalysis analysis = new ImageAnalysis.Builder()
				.setResolutionSelector(selector)
				.setBackpressureStrategy(ImageAnalysis.STRATEGY_KEEP_ONLY_LATEST)
				.build();
				analysis.setAnalyzer(analysisExecutor, this::analyzeImage);
				provider.unbindAll();
				provider.bindToLifecycle(
					this,
					CameraSelector.DEFAULT_BACK_CAMERA,
					preview,
					analysis
				);
			} catch (Exception ex) {
				finishWithError("Could not start the camera: " + messageOf(ex));
			}
		}, ContextCompat.getMainExecutor(this));
	}

	private void analyzeImage(ImageProxy image) {
		try {
			if (finished.get()) {
				return;
			}
			YuvFrame frame = extractLuminance(image);
			if (frame == null) {
				return;
			}
			Map<DecodeHintType, Object> hints = new EnumMap<>(DecodeHintType.class);
			hints.put(DecodeHintType.POSSIBLE_FORMATS, Collections.singletonList(BarcodeFormat.QR_CODE));
			hints.put(DecodeHintType.TRY_HARDER, Boolean.TRUE);
			PlanarYUVLuminanceSource source = new PlanarYUVLuminanceSource(
				frame.data,
				frame.width,
				frame.height,
				0,
				0,
				frame.width,
				frame.height,
				false
			);
			BinaryBitmap bitmap = new BinaryBitmap(new HybridBinarizer(source));
			Result result = qrReader.decode(bitmap, hints);
			String text = result.getText();
			if (text != null && !text.isEmpty()) {
				deliverResult(text);
			}
		} catch (ReaderException ignored) {
		} catch (RuntimeException ex) {
			Log.w(TAG, "QR analysis error", ex);
		} finally {
			qrReader.reset();
			image.close();
		}
	}

	private static YuvFrame extractLuminance(ImageProxy image) {
		if (image.getPlanes().length == 0) {
			return null;
		}
		ImageProxy.PlaneProxy plane = image.getPlanes()[0];
		ByteBuffer buffer = plane.getBuffer();
		int width = image.getWidth();
		int height = image.getHeight();
		int rowStride = plane.getRowStride();
		int pixelStride = plane.getPixelStride();
		if (width <= 0 || height <= 0) {
			return null;
		}
		byte[] luminance = new byte[width * height];
		if (pixelStride == 1 && rowStride == width) {
			buffer.rewind();
			buffer.get(luminance, 0, luminance.length);
		} else {
			int out = 0;
			for (int row = 0; row < height; row++) {
				int rowStart = row * rowStride;
				for (int col = 0; col < width; col++) {
					luminance[out++] = buffer.get(rowStart + col * pixelStride);
				}
			}
		}
		return rotateLuminance(
			luminance,
			width,
			height,
			image.getImageInfo().getRotationDegrees()
		);
	}

	private static YuvFrame rotateLuminance(byte[] source, int width, int height, int rotation) {
		int normalized = ((rotation % 360) + 360) % 360;
		if (normalized == 0) {
			return new YuvFrame(source, width, height);
		}
		byte[] rotated = new byte[source.length];
		if (normalized == 180) {
			for (int y = 0; y < height; y++) {
				for (int x = 0; x < width; x++) {
					rotated[(height - 1 - y) * width + (width - 1 - x)] = source[y * width + x];
				}
			}
			return new YuvFrame(rotated, width, height);
		}
		if (normalized == 90) {
			for (int y = 0; y < height; y++) {
				for (int x = 0; x < width; x++) {
					int newX = height - 1 - y;
					int newY = x;
					rotated[newY * height + newX] = source[y * width + x];
				}
			}
		} else {
			for (int y = 0; y < height; y++) {
				for (int x = 0; x < width; x++) {
					int newX = y;
					int newY = width - 1 - x;
					rotated[newY * height + newX] = source[y * width + x];
				}
			}
		}
		return new YuvFrame(rotated, height, width);
	}

	private void deliverResult(final String text) {
		if (!finished.compareAndSet(false, true)) {
			return;
		}
		runOnUiThread(() -> {
			Intent data = new Intent();
			data.putExtra(EXTRA_RESULT, text);
			setResult(RESULT_OK, data);
			finish();
		});
	}

	private void cancelScan() {
		if (!finished.compareAndSet(false, true)) {
			return;
		}
		setResult(RESULT_CANCELED);
		finish();
	}

	private void finishWithError(final String message) {
		if (!finished.compareAndSet(false, true)) {
			return;
		}
		runOnUiThread(() -> {
			Intent data = new Intent();
			data.putExtra(EXTRA_ERROR, message);
			setResult(RESULT_OK, data);
			finish();
		});
	}

	private static String messageOf(Throwable throwable) {
		String message = throwable.getMessage();
		return message == null || message.isEmpty() ? "unknown error" : message;
	}

	private int dp(int value) {
		return Math.round(value * getResources().getDisplayMetrics().density);
	}

	@Override
	protected void onDestroy() {
		finished.set(true);
		analysisExecutor.shutdownNow();
		if (cameraProvider != null) {
			cameraProvider.unbindAll();
			cameraProvider = null;
		}
		super.onDestroy();
	}

	private static final class YuvFrame {
		final byte[] data;
		final int width;
		final int height;

		YuvFrame(byte[] data, int width, int height) {
			this.data = data;
			this.width = width;
			this.height = height;
		}
	}
}
