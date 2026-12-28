package dev.relay.mobile;

import android.media.AudioAttributes;
import android.media.AudioFormat;
import android.media.AudioTrack;
import android.media.MediaCodec;
import android.media.MediaCodecInfo;
import android.media.MediaCodecList;
import android.media.MediaFormat;
import android.os.Build;
import android.view.Surface;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.util.Arrays;
import java.util.function.Consumer;

final class VideoPlayer {
    private final long handle;
    private final String sessionId;
    private final Surface surface;
    private final int width, height;
    private final boolean audio;
    private final Consumer<String> failure;
    private volatile boolean running;
    private Thread videoThread, audioThread;

    VideoPlayer(long handle, String sessionId, Surface surface, int width, int height, boolean audio, Consumer<String> failure) {
        this.handle = handle; this.sessionId = sessionId; this.surface = surface; this.width = width; this.height = height;
        this.audio = audio; this.failure = failure;
    }
    void start() {
        running = true;
        videoThread = new Thread(this::video, "Relay video");
        videoThread.start();
        if (audio) { audioThread = new Thread(this::audio, "Relay audio"); audioThread.start(); }
    }
    void stop() { running = false; }
    private static void sleep() throws InterruptedException { Thread.sleep(5); }
    private static int startCode(byte[] data, int index, int end) {
        for (int i = index; i + 2 < end; i++) {
            if (data[i] == 0 && data[i+1] == 0 &&
                (data[i+2] == 1 || (i+3 < end && data[i+2] == 0 && data[i+3] == 1))) return i;
        }
        return -1;
    }
    private static int prefix(byte[] data, int i) { return data[i+2] == 1 ? 3 : 4; }
    private static byte[][] parameterSets(byte[] data, int start, int end) {
        byte[] sps = null, pps = null;
        int pos = startCode(data,start,end);
        while (pos >= 0) {
            int nal = pos + prefix(data,pos);
            int next = startCode(data,nal,end);
            int limit = next < 0 ? end : next;
            if (nal < limit) {
                int type = data[nal] & 31;
                if (type == 7) sps = Arrays.copyOfRange(data,pos,limit);
                if (type == 8) pps = Arrays.copyOfRange(data,pos,limit);
            }
            pos = next;
        }
        if (sps == null || pps == null) throw new IllegalStateException("Missing H.264 parameter sets");
        return new byte[][] {sps,pps};
    }
    private MediaCodec decoder(byte[][] sets) throws Exception {
        MediaFormat format = MediaFormat.createVideoFormat("video/avc", width, height);
        format.setByteBuffer("csd-0", ByteBuffer.wrap(sets[0]));
        format.setByteBuffer("csd-1", ByteBuffer.wrap(sets[1]));
        format.setInteger(MediaFormat.KEY_PRIORITY, 0);
        if (Build.VERSION.SDK_INT >= 30) format.setInteger(MediaFormat.KEY_LOW_LATENCY, 1);
        for (MediaCodecInfo info : new MediaCodecList(MediaCodecList.REGULAR_CODECS).getCodecInfos()) {
            if (info.isEncoder() || !info.isHardwareAccelerated()) continue;
            boolean supported = false;
            for (String type : info.getSupportedTypes()) if (type.equalsIgnoreCase("video/avc")) supported = true;
            if (!supported) continue;
            MediaCodec codec = MediaCodec.createByCodecName(info.getName());
            try { codec.configure(format,surface,null,0); codec.start(); return codec; }
            catch (Exception e) { codec.release(); }
        }
        throw new IllegalStateException("No compatible hardware H.264 decoder is available");
    }
    private void video() {
        MediaCodec codec = null;
        byte[][] config = null;
        byte[] pending = null;
        MediaCodec.BufferInfo info = new MediaCodec.BufferInfo();
        try {
            while (running && surface.isValid()) {
                if (pending == null) pending = NativeBridge.take(handle,sessionId,1);
                if (pending != null) {
                    if (pending.length < 17) throw new IllegalStateException("Invalid video frame");
                    ByteBuffer header = ByteBuffer.wrap(pending).order(ByteOrder.BIG_ENDIAN);
                    long timestamp = header.getLong();
                    boolean key = header.get() != 0;
                    int params = header.getInt(), length = header.getInt();
                    if (params < 0 || length <= 0 || 17L + params + length != pending.length)
                        throw new IllegalStateException("Invalid video frame");
                    if (key) {
                        byte[][] next = parameterSets(pending,17,17+params);
                        if (codec == null || !Arrays.deepEquals(config,next)) {
                            if (codec != null) { codec.stop(); codec.release(); codec = null; }
                            codec = decoder(next); config = next;
                        }
                    }
                    if (codec == null) { pending = null; continue; }
                    int input = codec.dequeueInputBuffer(0);
                    if (input >= 0) {
                        ByteBuffer buffer = codec.getInputBuffer(input);
                        if (buffer == null || buffer.capacity() < length) throw new IllegalStateException("Video buffer is too small");
                        buffer.clear(); buffer.put(pending,17+params,length);
                        codec.queueInputBuffer(input,0,length,timestamp,key ? MediaCodec.BUFFER_FLAG_KEY_FRAME : 0);
                        pending = null;
                    }
                }
                if (codec != null) {
                    int output;
                    while ((output = codec.dequeueOutputBuffer(info,0)) >= 0) codec.releaseOutputBuffer(output,true);
                }
                sleep();
            }
        } catch (Exception e) { if (running) failure.accept(e.getMessage() == null ? "Video decoder failed" : e.getMessage()); }
        finally {
            if (codec != null) {
                try { codec.stop(); } catch (Exception ignored) {}
                codec.release();
            }
        }
    }
    private void audio() {
        AudioTrack track = null;
        try {
            int min = AudioTrack.getMinBufferSize(48000,AudioFormat.CHANNEL_OUT_STEREO,AudioFormat.ENCODING_PCM_16BIT);
            if (min <= 0) throw new IllegalStateException("Audio output is unavailable");
            track = new AudioTrack.Builder()
                .setAudioAttributes(new AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_MEDIA).setContentType(AudioAttributes.CONTENT_TYPE_MUSIC).build())
                .setAudioFormat(new AudioFormat.Builder().setSampleRate(48000).setChannelMask(AudioFormat.CHANNEL_OUT_STEREO)
                    .setEncoding(AudioFormat.ENCODING_PCM_16BIT).build())
                .setBufferSizeInBytes(Math.max(min,7680)).setTransferMode(AudioTrack.MODE_STREAM).build();
            track.play();
            while (running) {
                byte[] pcm = NativeBridge.take(handle,sessionId,2);
                if (pcm == null) { sleep(); continue; }
                int offset = 0;
                while (running && offset < pcm.length) {
                    int written = track.write(pcm,offset,pcm.length-offset,AudioTrack.WRITE_BLOCKING);
                    if (written < 0) throw new IllegalStateException("Audio output failed");
                    offset += written;
                }
            }
        } catch (Exception e) { if (running) failure.accept(e.getMessage() == null ? "Audio output failed" : e.getMessage()); }
        finally { if (track != null) { try { track.stop(); } catch (Exception ignored) {} track.release(); } }
    }
}