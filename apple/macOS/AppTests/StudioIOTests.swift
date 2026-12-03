import XCTest
import AVFoundation
import SnapEyeKit
@testable import SnapEye

final class StudioIOTests: XCTestCase {
    func testEngineFramesBecomePicturesPerFeed() throws {
        let src = EngineFrameSource()
        XCTAssertNil(src.frame(for: .main, pixelSize: .zero), "nothing yet")
        var px = Data(count: 4 * 2 * 2)
        for i in stride(from: 0, to: px.count, by: 4) { px[i] = 255; px[i + 3] = 255 }   // red, opaque
        src.push(.main, width: 2, height: 2, rgba: px)
        src.push(.stage, width: 3, height: 1, rgba: Data(count: 12))
        let m = try XCTUnwrap(src.frame(for: .main, pixelSize: .zero))
        XCTAssertEqual(m.width, 2); XCTAssertEqual(m.height, 2)
        let bytes = try XCTUnwrap(m.dataProvider?.data as Data?)
        XCTAssertEqual(bytes[0], 255); XCTAssertEqual(bytes[1], 0)
        XCTAssertEqual(try XCTUnwrap(src.frame(for: .stage, pixelSize: .zero)).width, 3)
        src.push(.main, width: 2, height: 2, rgba: Data(count: 3))   // wrong size is ignored
        XCTAssertEqual(try XCTUnwrap(src.frame(for: .main, pixelSize: .zero)).width, 2)
    }

    func testMicrophoneConvertsStereo48kFloatToMono16kInt16() throws {
        let fmt = AVAudioFormat(commonFormat: .pcmFormatFloat32, sampleRate: 48_000, channels: 2, interleaved: false)!
        let buf = AVAudioPCMBuffer(pcmFormat: fmt, frameCapacity: 4800)!
        buf.frameLength = 4800
        for i in 0..<4800 {   // 440 Hz tone, half scale, same in both channels
            let v = Float(0.5 * sin(2 * Double.pi * 440 * Double(i) / 48_000))
            buf.floatChannelData![0][i] = v; buf.floatChannelData![1][i] = v
        }
        let out = try XCTUnwrap(AutopilotMicrophone.Converter(outputRate: 16_000).convert(buf))
        XCTAssertEqual(Double(out.count), 1600, accuracy: 300, "0.1 s at 16 kHz, minus the resampler's first-chunk priming")
        let peak = out.map { abs(Int($0)) }.max() ?? 0
        XCTAssertGreaterThan(peak, 12_000); XCTAssertLessThan(peak, 17_500, "about half of 32767")
    }
}
