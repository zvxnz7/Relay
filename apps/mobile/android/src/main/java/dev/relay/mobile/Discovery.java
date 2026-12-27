package dev.relay.mobile;

import android.content.Context;
import android.net.nsd.NsdManager;
import android.net.nsd.NsdServiceInfo;
import android.net.wifi.WifiManager;
import android.os.Handler;
import android.os.Looper;
import java.net.Inet6Address;
import java.net.InetAddress;
import java.util.ArrayDeque;
import java.util.LinkedHashMap;
import java.util.Map;
import java.util.function.Consumer;

/** mDNS entries are untrusted hints. Connections still require a pinned certificate. */
final class Discovery {
    static final class Entry {
        final String id, name, address;
        Entry(String id,String name,String address) { this.id=id; this.name=name; this.address=address; }
    }
    private final NsdManager nsd;
    private final WifiManager.MulticastLock lock;
    private final Handler main=new Handler(Looper.getMainLooper());
    private final Map<String,Entry> entries=new LinkedHashMap<>();
    private final ArrayDeque<NsdServiceInfo> pending=new ArrayDeque<>();
    private final Consumer<String> errors;
    private final Runnable changed;
    private NsdManager.DiscoveryListener listener;
    private boolean resolving, active;
    Discovery(Context context, Runnable changed, Consumer<String> errors) {
        nsd=(NsdManager)context.getSystemService(Context.NSD_SERVICE);
        WifiManager wifi=(WifiManager)context.getApplicationContext().getSystemService(Context.WIFI_SERVICE);
        lock=wifi==null?null:wifi.createMulticastLock("Relay discovery");
        if(lock!=null) lock.setReferenceCounted(false);
        this.changed=changed; this.errors=errors;
    }
    Map<String,Entry> entries() { return new LinkedHashMap<>(entries); }
    void start() {
        if(active || nsd==null) return;
        try {
            if(lock!=null) lock.acquire();
            active=true;
            listener=new NsdManager.DiscoveryListener() {
                @Override public void onDiscoveryStarted(String type) {}
                @Override public void onDiscoveryStopped(String type) {}
                @Override public void onStartDiscoveryFailed(String type,int code) {
                    main.post(() -> { stop(); errors.accept("Discovery could not start ("+code+")"); });
                }
                @Override public void onStopDiscoveryFailed(String type,int code) {}
                @Override public void onServiceFound(NsdServiceInfo info) {
                    main.post(() -> { if(active) { pending.add(info); resolveNext(); } });
                }
                @Override public void onServiceLost(NsdServiceInfo info) {
                    main.post(() -> { entries.remove(info.getServiceName()); changed.run(); });
                }
            };
            nsd.discoverServices("_relay._udp.",NsdManager.PROTOCOL_DNS_SD,listener);
        } catch(Exception e) { stop(); errors.accept("Discovery unavailable: "+e.getMessage()); }
    }
    @SuppressWarnings("deprecation") private void resolveNext() {
        if(!active || resolving || pending.isEmpty()) return;
        NsdServiceInfo info=pending.removeFirst();
        resolving=true;
        try {
            nsd.resolveService(info,new NsdManager.ResolveListener() {
                @Override public void onResolveFailed(NsdServiceInfo ignored,int error) {
                    main.post(() -> { resolving=false; resolveNext(); });
                }
                @Override public void onServiceResolved(NsdServiceInfo service) {
                    main.post(() -> {
                        resolving=false;
                        if(active) {
                            byte[] raw=service.getAttributes().get("id");
                            String id=raw==null?"":new String(raw,java.nio.charset.StandardCharsets.UTF_8);
                            InetAddress host=service.getHost();
                            if(host!=null && id.matches("[a-fA-F0-9]{64}") && service.getPort()>0) {
                                String ip=host.getHostAddress();
                                if(host instanceof Inet6Address) ip="["+ip+"]";
                                entries.put(service.getServiceName(),new Entry(id,service.getServiceName(),ip+":"+service.getPort()));
                                changed.run();
                            }
                            resolveNext();
                        }
                    });
                }
            });
        } catch(Exception e) { resolving=false; resolveNext(); }
    }
    void stop() {
        active=false; pending.clear(); entries.clear(); resolving=false;
        if(listener!=null && nsd!=null) {
            try { nsd.stopServiceDiscovery(listener); } catch(IllegalArgumentException ignored) {}
            listener=null;
        }
        if(lock!=null && lock.isHeld()) lock.release();
    }
}