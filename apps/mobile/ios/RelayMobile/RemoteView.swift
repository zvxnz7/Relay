import AVFoundation
import CoreMedia
import CoreVideo
import SwiftUI
import VideoToolbox

private func annexBUnits(_ data: Data) -> [Data] {
    let b = [UInt8](data)
    func code(_ i: Int) -> Int {
        guard i + 2 < b.count, b[i] == 0, b[i+1] == 0 else { return 0 }
        if b[i+2] == 1 { return 3 }
        if i+3 < b.count, b[i+2] == 0, b[i+3] == 1 { return 4 }
        return 0
    }
    var starts: [(Int, Int)] = [], i = 0
    while i < b.count {
        let n = code(i)
        if n > 0 { starts.append((i, n)); i += n } else { i += 1 }
    }
    return starts.indices.compactMap { index in
        let start = starts[index].0 + starts[index].1
        let end = index+1 < starts.count ? starts[index+1].0 : b.count
        return start < end ? Data(b[start..<end]) : nil
    }
}

private final class HardwareDecoder {
    private var session: VTDecompressionSession?
    private var format: CMVideoFormatDescription?
    private var config = Data()
    private let output: (CVImageBuffer, CMTime) -> Void

    init(output: @escaping (CVImageBuffer, CMTime) -> Void) { self.output = output }

    func close() {
        if let session {
            VTDecompressionSessionWaitForAsynchronousFrames(session)
            VTDecompressionSessionInvalidate(session)
        }
        session = nil; format = nil; config = Data()
    }
    deinit { close() }

    private func configure(_ sets: Data) throws {
        if session != nil && config == sets { return }
        close()
        let units = annexBUnits(sets)
        guard let sps = units.first(where: { ($0.first ?? 0) & 31 == 7 }),
              let pps = units.first(where: { ($0.first ?? 0) & 31 == 8 }) else {
            throw RelayError("Missing H.264 parameter sets")
        }
        var description: CMVideoFormatDescription?
        let status: OSStatus = sps.withUnsafeBytes { sp in
            pps.withUnsafeBytes { pp in
                guard let s = sp.bindMemory(to: UInt8.self).baseAddress,
                      let p = pp.bindMemory(to: UInt8.self).baseAddress else { return -1 }
                var pointers: [UnsafePointer<UInt8>] = [s,p]
                var sizes = [sps.count,pps.count]
                return CMVideoFormatDescriptionCreateFromH264ParameterSets(
                    allocator: kCFAllocatorDefault, parameterSetCount: 2,
                    parameterSetPointers: &pointers, parameterSetSizes: &sizes,
                    nalUnitHeaderLength: 4, formatDescriptionOut: &description)
            }
        }
        guard status == noErr, let description else { throw RelayError("Invalid H.264 format (\(status))") }
        var callback = VTDecompressionOutputCallbackRecord(
            decompressionOutputCallback: { ref, _, status, _, image, pts, _ in
                guard status == noErr, let ref, let image else { return }
                Unmanaged<HardwareDecoder>.fromOpaque(ref).takeUnretainedValue().output(image,pts)
            }, decompressionOutputRefCon: Unmanaged.passUnretained(self).toOpaque())
        var decoder: VTDecompressionSession?
        let specification = [kVTVideoDecoderSpecification_RequireHardwareAcceleratedVideoDecoder: true] as CFDictionary
        let imageOptions = [kCVPixelBufferPixelFormatTypeKey: kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange] as CFDictionary
        let result = VTDecompressionSessionCreate(allocator: kCFAllocatorDefault,
            formatDescription: description, decoderSpecification: specification,
            imageBufferAttributes: imageOptions, outputCallback: &callback, decompressionSessionOut: &decoder)
        guard result == noErr, let decoder else { throw RelayError("Hardware H.264 decoding unavailable (\(result))") }
        session = decoder; format = description; config = sets
    }

    func submit(_ frame: Data) throws {
        let bytes = [UInt8](frame)
        guard bytes.count >= 17 else { throw RelayError("Invalid video frame") }
        func integer(_ offset: Int, _ n: Int) -> UInt64 {
            bytes[offset..<offset+n].reduce(0) { ($0 << 8) | UInt64($1) }
        }
        let timestamp = integer(0,8), key = bytes[8] != 0
        let params = Int(integer(9,4)), length = Int(integer(13,4))
        guard params <= 65536, length > 0, length <= 16*1024*1024,
              17+params+length == bytes.count, timestamp <= UInt64(Int64.max) else {
            throw RelayError("Invalid video frame length")
        }
        if key { try configure(Data(bytes[17..<17+params])) }
        guard let session, let format else { return }
        let nals = annexBUnits(Data(bytes[17+params...]))
        guard !nals.isEmpty else { throw RelayError("Invalid H.264 access unit") }
        var avcc = Data()
        for nal in nals {
            var n = UInt32(nal.count).bigEndian
            withUnsafeBytes(of: &n) { avcc.append(contentsOf: $0) }
            avcc.append(nal)
        }
        var block: CMBlockBuffer?
        let create = CMBlockBufferCreateWithMemoryBlock(allocator: kCFAllocatorDefault,
            memoryBlock: nil, blockLength: avcc.count, blockAllocator: kCFAllocatorDefault,
            customBlockSource: nil, offsetToData: 0, dataLength: avcc.count, flags: 0, blockBufferOut: &block)
        guard create == noErr, let block else { throw RelayError("Could not allocate video buffer") }
        let copied = avcc.withUnsafeBytes { raw -> OSStatus in
            guard let base = raw.baseAddress else { return -1 }
            return CMBlockBufferReplaceDataBytes(with: base, blockBuffer: block,
                offsetIntoDestination: 0, dataLength: raw.count)
        }
        guard copied == noErr else { throw RelayError("Could not copy video buffer") }
        var timing = CMSampleTimingInfo(duration: .invalid,
            presentationTimeStamp: CMTime(value: Int64(timestamp), timescale: 1_000_000), decodeTimeStamp: .invalid)
        var size = avcc.count
        var sample: CMSampleBuffer?
        let made = CMSampleBufferCreateReady(allocator: kCFAllocatorDefault, dataBuffer: block,
            formatDescription: format, sampleCount: 1, sampleTimingEntryCount: 1,
            sampleTimingArray: &timing, sampleSizeEntryCount: 1, sampleSizeArray: &size, sampleBufferOut: &sample)
        guard made == noErr, let sample else { throw RelayError("Could not create video sample") }
        let decoded = VTDecompressionSessionDecodeFrame(session, sampleBuffer: sample, flags: [],
            frameRefcon: nil, infoFlagsOut: nil)
        guard decoded == noErr else { throw RelayError("Video decode failed (\(decoded))") }
    }
}

private final class AudioOutput {
    private let engine = AVAudioEngine()
    private let player = AVAudioPlayerNode()
    private let format: AVAudioFormat
    private var queued = 0
    private let queue: DispatchQueue

    init(queue: DispatchQueue) throws {
        self.queue = queue
        guard let format = AVAudioFormat(commonFormat: .pcmFormatInt16, sampleRate: 48000, channels: 2, interleaved: true)
        else { throw RelayError("Audio format unavailable") }
        self.format = format
        try AVAudioSession.sharedInstance().setCategory(.playback, mode: .default, options: [.mixWithOthers])
        engine.attach(player); engine.connect(player, to: engine.mainMixerNode, format: format)
        try engine.start(); player.play()
    }
    func play(_ data: Data) {
        guard data.count == 3840, queued < 5,
              let buffer = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: 960) else { return }
        buffer.frameLength = 960
        let buffers = UnsafeMutableAudioBufferListPointer(buffer.mutableAudioBufferList)
        guard let destination = buffers.first?.mData else { return }
        data.withUnsafeBytes { if let source = $0.baseAddress { destination.copyMemory(from: source, byteCount: $0.count) } }
        queued += 1
        player.scheduleBuffer(buffer) { [weak self] in
            guard let self else { return }
            self.queue.async { self.queued = max(0,self.queued-1) }
        }
    }
    func close() { player.stop(); engine.stop() }
}

private final class DisplaySurface: UIView {
    let display = AVSampleBufferDisplayLayer()
    var remoteSize = CGSize.zero
    var trackpad = false
    var input: (([String: Any]) -> Void)?
    private var last = CGPoint.zero
    private var origin = CGPoint.zero
    private var held = false, multi = false, longPressed = false
    private var pointerButtons = Set<String>()
    private var keysDown = Set<Int>()
    private var hold: DispatchWorkItem?

    override init(frame: CGRect) {
        super.init(frame: frame)
        backgroundColor = .black
        display.videoGravity = .resizeAspect
        layer.addSublayer(display)
        isMultipleTouchEnabled = true
        let hover = UIHoverGestureRecognizer(target: self, action: #selector(hovered(_:)))
        hover.allowedTouchTypes = [NSNumber(value: UITouch.TouchType.indirectPointer.rawValue)]
        addGestureRecognizer(hover)
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) is unavailable") }
    override var canBecomeFirstResponder: Bool { true }
    override func didMoveToWindow() {
        super.didMoveToWindow()
        if window != nil { becomeFirstResponder() } else { releaseInput() }
    }
    override func layoutSubviews() { super.layoutSubviews(); display.frame = bounds }
    private func button(_ name: String, _ down: Bool) { input?(["type":"button","button":name,"down":down]) }
    private func syncPointer(_ mask: UIEvent.ButtonMask) {
        var next = Set<String>()
        if mask.contains(.primary) { next.insert("left") }
        if mask.contains(.secondary) { next.insert("right") }
        for name in pointerButtons.subtracting(next) { button(name,false) }
        for name in next.subtracting(pointerButtons) { button(name,true) }
        pointerButtons=next
    }
    private func absolute(_ p: CGPoint) {
        guard remoteSize.width > 0, remoteSize.height > 0, bounds.width > 0, bounds.height > 0 else { return }
        let scale = min(bounds.width/remoteSize.width,bounds.height/remoteSize.height)
        let w = remoteSize.width*scale, h = remoteSize.height*scale
        let x = max(0,min(1,(p.x-(bounds.width-w)/2)/w))
        let y = max(0,min(1,(p.y-(bounds.height-h)/2)/h))
        input?(["type":"absolute","x":Int(x*65535),"y":Int(y*65535)])
    }
    @objc private func hovered(_ gesture: UIHoverGestureRecognizer) {
        if gesture.state == .changed || gesture.state == .began { absolute(gesture.location(in:self)) }
    }
    override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent?) {
        guard let touch = touches.first else { return }
        let p = touch.location(in:self)
        if touch.type == .indirectPointer {
            absolute(p)
            let mask=event?.buttonMask ?? []
            syncPointer(mask.isEmpty ? .primary : mask)
            return
        }
        if (event?.allTouches?.count ?? 1) > 1 {
            multi = true; hold?.cancel()
            if held { button("left",false); held = false }
            last = p; return
        }
        multi = false; longPressed = false; origin = p; last = p
        if !trackpad { absolute(p); button("left",true); held = true }
        let work = DispatchWorkItem { [weak self] in
            guard let self, !self.multi else { return }
            self.longPressed = true
            if self.held { self.button("left",false); self.held = false }
            if self.trackpad { self.button("left",true); self.held = true }
            else { self.button("right",true); self.button("right",false) }
        }
        hold = work; DispatchQueue.main.asyncAfter(deadline:.now()+0.5,execute:work)
    }
    override func touchesMoved(_ touches: Set<UITouch>, with event: UIEvent?) {
        guard let p = touches.first?.location(in:self) else { return }
        if touches.first?.type == .indirectPointer {
            absolute(p); syncPointer(event?.buttonMask ?? []); return
        }
        if hypot(p.x-origin.x,p.y-origin.y) > 12 { hold?.cancel() }
        if multi {
            input?(["type":"scroll","vertical":Int(max(-1200,min(1200,(p.y-last.y)*4))),"horizontal":0])
        } else if trackpad {
            input?(["type":"relative","dx":Int(max(-32767,min(32767,(p.x-last.x)*2))),
                    "dy":Int(max(-32767,min(32767,(p.y-last.y)*2)))])
        } else { absolute(p) }
        last = p
    }
    override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent?) {
        if touches.first?.type == .indirectPointer { syncPointer([]); return }
        hold?.cancel()
        if held { button("left",false); held = false }
        else if trackpad && !multi && !longPressed, let p = touches.first?.location(in:self), hypot(p.x-origin.x,p.y-origin.y) < 16 {
            button("left",true); button("left",false)
        }
        multi = false
    }
    override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent?) { releaseInput() }
    func releaseInput() {
        hold?.cancel()
        if held { button("left",false); held = false }
        syncPointer([])
        for code in keysDown { input?(["type":"key","usage":code,"down":false]) }
        keysDown.removeAll(); multi=false
    }
    override func pressesBegan(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        var handled = false
        for press in presses { if let key = press.key {
            let code = Int(key.keyCode.rawValue)
            if code >= 4 && code <= 0xe7 {
                if keysDown.insert(code).inserted { input?(["type":"key","usage":code,"down":true]) }
                handled = true
            }
        }}
        if !handled { super.pressesBegan(presses,with:event) }
    }
    override func pressesEnded(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        var handled = false
        for press in presses { if let key = press.key {
            let code = Int(key.keyCode.rawValue)
            if code >= 4 && code <= 0xe7 {
                keysDown.remove(code); input?(["type":"key","usage":code,"down":false]); handled = true
            }
        }}
        if !handled { super.pressesEnded(presses,with:event) }
    }
    override func pressesCancelled(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        let handled = !keysDown.isEmpty
        releaseInput()
        if !handled { super.pressesCancelled(presses,with:event) }
    }
    func present(_ image: CVImageBuffer, pts: CMTime) {
        var description: CMVideoFormatDescription?
        guard CMVideoFormatDescriptionCreateForImageBuffer(allocator:kCFAllocatorDefault,imageBuffer:image,
            formatDescriptionOut:&description) == noErr, let description else { return }
        var timing = CMSampleTimingInfo(duration:.invalid,presentationTimeStamp:pts,decodeTimeStamp:.invalid)
        var sample: CMSampleBuffer?
        guard CMSampleBufferCreateReadyWithImageBuffer(allocator:kCFAllocatorDefault,imageBuffer:image,
            formatDescription:description,sampleTiming:&timing,sampleBufferOut:&sample) == noErr, let sample else { return }
        if let attachments = CMSampleBufferGetSampleAttachmentsArray(sample,createIfNecessary:true) {
            let dictionary = unsafeBitCast(CFArrayGetValueAtIndex(attachments,0),to:CFMutableDictionary.self)
            CFDictionarySetValue(dictionary,Unmanaged.passUnretained(kCMSampleAttachmentKey_DisplayImmediately).toOpaque(),
                Unmanaged.passUnretained(kCFBooleanTrue).toOpaque())
        }
        if display.status == .failed { display.flush() }
        if display.isReadyForMoreMediaData { display.enqueue(sample) }
    }
}

private final class VideoPump {
    private let bridge: RelayBridge
    private weak var surface: DisplaySurface?
    private let queue = DispatchQueue(label:"dev.relay.mobile.video",qos:.userInteractive)
    private let audioEnabled: Bool
    private let session: String
    private let failure: (String) -> Void
    private var timer: DispatchSourceTimer?
    private var decoder: HardwareDecoder?
    private var audio: AudioOutput?

    init(bridge: RelayBridge, session: String, surface: DisplaySurface, audio: Bool, failure: @escaping (String) -> Void) {
        self.bridge=bridge; self.session=session; self.surface=surface; self.audioEnabled=audio; self.failure=failure
    }
    func start() {
        queue.async { [self] in
            guard timer == nil else { return }
            decoder = HardwareDecoder { [weak surface] image, pts in
                DispatchQueue.main.async { surface?.present(image,pts:pts) }
            }
            do { if audioEnabled { audio = try AudioOutput(queue:queue) } }
            catch { DispatchQueue.main.async { [failure] in failure(error.localizedDescription) }; return }
            let source = DispatchSource.makeTimerSource(queue:queue)
            source.schedule(deadline:.now(),repeating:.milliseconds(5),leeway:.milliseconds(2))
            source.setEventHandler { [weak self] in
                guard let self else { return }
                do {
                    if let frame = self.bridge.take(1,session:self.session) { try self.decoder?.submit(frame) }
                    if self.audioEnabled, let pcm = self.bridge.take(2,session:self.session) { self.audio?.play(pcm) }
                } catch {
                    self.stop()
                    DispatchQueue.main.async { [failure = self.failure] in failure(error.localizedDescription) }
                }
            }
            timer=source; source.resume()
        }
    }
    func stop() {
        queue.async { [self] in
            timer?.cancel(); timer=nil
            decoder?.close(); decoder=nil
            audio?.close(); audio=nil
        }
    }
}

struct RemoteSurface: UIViewRepresentable {
    let bridge: RelayBridge
    let session: String
    let size: CGSize
    let audio: Bool
    let trackpad: Bool
    let input: ([String: Any]) -> Void
    let release: () -> Void
    let failure: (String) -> Void

    final class Coordinator {
        fileprivate var pump: VideoPump?
        fileprivate let release: () -> Void
        init(release: @escaping () -> Void) { self.release=release }
    }
    func makeCoordinator() -> Coordinator { Coordinator(release:release) }
    func makeUIView(context: Context) -> UIView {
        let view=DisplaySurface(frame:.zero)
        view.remoteSize=size; view.trackpad=trackpad; view.input=input
        let pump=VideoPump(bridge:bridge,session:session,surface:view,audio:audio,failure:failure)
        context.coordinator.pump=pump; pump.start()
        return view
    }
    func updateUIView(_ uiView: UIView, context: Context) {
        if let view=uiView as? DisplaySurface { view.trackpad=trackpad; view.input=input; view.remoteSize=size }
    }
    static func dismantleUIView(_ uiView: UIView, coordinator: Coordinator) {
        (uiView as? DisplaySurface)?.releaseInput()
        coordinator.release()
        coordinator.pump?.stop(); coordinator.pump=nil
    }
}
