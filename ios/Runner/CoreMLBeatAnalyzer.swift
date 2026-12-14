import CoreML
import Flutter
import UIKit

final class CoreMLBeatAnalyzer {
  private var model: MLModel?
  private var idleWorkItem: DispatchWorkItem?
  private let queue = DispatchQueue(label: "com.betterytm.coreml.beat", qos: .userInitiated)

  func register(with messenger: FlutterBinaryMessenger) {
    let ch = FlutterMethodChannel(name: "com.betterytm/coreml_beat", binaryMessenger: messenger)
    ch.setMethodCallHandler { [weak self] call, result in
      guard let self = self else {
        result(FlutterError(code: "DEALLOCATED", message: "CoreMLBeatAnalyzer released", details: nil))
        return
      }
      switch call.method {
      case "isModelAvailable":
        result(self.compiledModelURL() != nil)
      case "infer":
        guard
          let args = call.arguments as? [String: Any],
          let melTyped = args["mel"] as? FlutterStandardTypedData
        else {
          result(FlutterError(code: "INVALID_ARGS", message: "Expected mel bytes", details: nil))
          return
        }
        self.infer(melBytes: melTyped.data, result: result)
      default:
        result(FlutterMethodNotImplemented)
      }
    }
  }

  private func compiledModelURL() -> URL? {
    let fm = FileManager.default
    guard let appSupport = fm.urls(for: .applicationSupportDirectory, in: .userDomainMask).first else {
      return nil
    }
    let primary = appSupport
      .appendingPathComponent("BetterYTM", isDirectory: true)
      .appendingPathComponent("Models", isDirectory: true)
      .appendingPathComponent("BeatThisFinal0.mlmodelc", isDirectory: true)
    if fm.fileExists(atPath: primary.path) {
      return primary
    }
    let legacy = appSupport
      .appendingPathComponent("BitChord", isDirectory: true)
      .appendingPathComponent("Models", isDirectory: true)
      .appendingPathComponent("BeatThisFinal0.mlmodelc", isDirectory: true)
    return fm.fileExists(atPath: legacy.path) ? legacy : nil
  }

  private func extractContiguousFloat32LE(from arr: MLMultiArray) -> Data? {
    let shape = arr.shape.map { $0.intValue }
    let strides = arr.strides.map { $0.intValue }
    guard !shape.isEmpty, shape.count == strides.count else { return nil }
    let totalCount = shape.reduce(1, *)
    guard totalCount > 0 else { return Data() }

    var out = [Float](repeating: 0, count: totalCount)
    var coords = [Int](repeating: 0, count: shape.count)

    for flatIdx in 0..<totalCount {
      var offset = 0
      for d in 0..<shape.count {
        offset += coords[d] * strides[d]
      }
      let val: Float
      switch arr.dataType {
      case .float32:
        val = arr.dataPointer.assumingMemoryBound(to: Float.self)[offset]
      case .double:
        val = Float(arr.dataPointer.assumingMemoryBound(to: Double.self)[offset])
      case .float16:
        if #available(iOS 14.0, *) {
          val = Float(arr.dataPointer.assumingMemoryBound(to: Float16.self)[offset])
        } else {
          return nil
        }
      default:
        val = arr[offset].floatValue
      }
      out[flatIdx] = val

      var dim = shape.count - 1
      while dim >= 0 {
        coords[dim] += 1
        if coords[dim] < shape[dim] {
          break
        }
        coords[dim] = 0
        dim -= 1
      }
    }

    var leData = Data(capacity: totalCount * 4)
    for v in out {
      var bits = v.bitPattern.littleEndian
      withUnsafeBytes(of: &bits) { leData.append(contentsOf: $0) }
    }
    return leData
  }

  private func infer(melBytes: Data, result: @escaping FlutterResult) {
    // 1500 frames * 128 mels * 4 bytes = 768,000 bytes
    let expectedBytes = 1500 * 128 * 4
    guard melBytes.count == expectedBytes else {
      result(nil)
      return
    }
    // Avoid Core ML ANE work while backgrounded
    if UIApplication.shared.applicationState == .background {
      result(nil)
      return
    }

    queue.async { [weak self] in
      guard let self = self else {
        DispatchQueue.main.async { result(nil) }
        return
      }
      self.idleWorkItem?.cancel()

      guard let model = self.loadOrReuseModel() else {
        DispatchQueue.main.async { result(nil) }
        return
      }

      do {
        let inputArr = try MLMultiArray(shape: [1, 1500, 128], dataType: .float32)
        melBytes.withUnsafeBytes { rawBuf in
          if let src = rawBuf.baseAddress?.assumingMemoryBound(to: Float.self) {
            let s0 = inputArr.strides[0].intValue
            let s1 = inputArr.strides[1].intValue
            let s2 = inputArr.strides[2].intValue
            let dst = inputArr.dataPointer.assumingMemoryBound(to: Float.self)
            for f in 0..<1500 {
              for m in 0..<128 {
                dst[0 * s0 + f * s1 + m * s2] = src[f * 128 + m]
              }
            }
          }
        }
        let provider = try MLDictionaryFeatureProvider(dictionary: [
          "spectrogram": MLFeatureValue(multiArray: inputArr)
        ])
        let out = try model.prediction(from: provider)
        guard
          let beatArr = out.featureValue(for: "beat")?.multiArrayValue,
          let downbeatArr = out.featureValue(for: "downbeat")?.multiArrayValue,
          let beatData = self.extractContiguousFloat32LE(from: beatArr),
          let downbeatData = self.extractContiguousFloat32LE(from: downbeatArr)
        else {
          DispatchQueue.main.async { result(nil) }
          return
        }

        self.scheduleIdleRelease()
        DispatchQueue.main.async {
          result([
            "beat": FlutterStandardTypedData(bytes: beatData),
            "downbeat": FlutterStandardTypedData(bytes: downbeatData),
          ])
        }
      } catch {
        DispatchQueue.main.async { result(nil) }
      }
    }
  }

  private func loadOrReuseModel() -> MLModel? {
    if let cached = self.model {
      return cached
    }
    guard let url = compiledModelURL() else {
      return nil
    }
    let cfg = MLModelConfiguration()
    // Never use .all or .cpuAndGPU to prevent background GPU assertions
    if #available(iOS 16.0, *) {
      cfg.computeUnits = .cpuAndNeuralEngine
    } else {
      cfg.computeUnits = .cpuOnly
    }
    if let loaded = try? MLModel(contentsOf: url, configuration: cfg) {
      self.model = loaded
      return loaded
    }
    return nil
  }

  private func scheduleIdleRelease() {
    let item = DispatchWorkItem { [weak self] in
      self?.model = nil
    }
    self.idleWorkItem = item
    queue.asyncAfter(deadline: .now() + 2.0, execute: item)
  }
}
