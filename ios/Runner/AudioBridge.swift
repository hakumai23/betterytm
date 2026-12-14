import AVFoundation
import Flutter
import UIKit

final class AudioBridge {
  private var channel: FlutterMethodChannel?
  private var observerTokens: [NSObjectProtocol] = []

  deinit {
    removeObservers()
  }

  func register(with messenger: FlutterBinaryMessenger) {
    let ch = FlutterMethodChannel(name: "com.betterytm/ios_audio", binaryMessenger: messenger)
    ch.setMethodCallHandler { [weak self] call, result in
      guard let self = self else {
        result(FlutterError(code: "DEALLOCATED", message: "AudioBridge released", details: nil))
        return
      }
      switch call.method {
      case "configurePlaybackSession":
        self.configurePlaybackSession(result: result)
      default:
        result(FlutterMethodNotImplemented)
      }
    }
    self.channel = ch
    observeNotifications()
  }

  private func configurePlaybackSession(result: @escaping FlutterResult) {
    do {
      let session = AVAudioSession.sharedInstance()
      try session.setCategory(.playback, mode: .default, options: [])
      try session.setActive(true)
      result(true)
    } catch {
      result(FlutterError(code: "AUDIO_SESSION", message: error.localizedDescription, details: nil))
    }
  }

  private func removeObservers() {
    let nc = NotificationCenter.default
    for token in observerTokens {
      nc.removeObserver(token)
    }
    observerTokens.removeAll()
  }

  private func observeNotifications() {
    removeObservers()
    let nc = NotificationCenter.default

    let routeToken = nc.addObserver(
      forName: AVAudioSession.routeChangeNotification,
      object: nil,
      queue: .main
    ) { [weak self] notification in
      guard
        let reasonRaw = notification.userInfo?[AVAudioSessionRouteChangeReasonKey] as? UInt,
        let reason = AVAudioSession.RouteChangeReason(rawValue: reasonRaw),
        reason == .oldDeviceUnavailable
      else { return }
      self?.channel?.invokeMethod("onOldDeviceUnavailable", arguments: nil)
    }
    observerTokens.append(routeToken)

    let intToken = nc.addObserver(
      forName: AVAudioSession.interruptionNotification,
      object: nil,
      queue: .main
    ) { [weak self] notification in
      guard
        let typeRaw = notification.userInfo?[AVAudioSessionInterruptionTypeKey] as? UInt,
        let kind = AVAudioSession.InterruptionType(rawValue: typeRaw)
      else { return }
      switch kind {
      case .began:
        self?.channel?.invokeMethod("onInterruptionBegan", arguments: nil)
      case .ended:
        let optsRaw = notification.userInfo?[AVAudioSessionInterruptionOptionKey] as? UInt ?? 0
        let shouldResume = AVAudioSession.InterruptionOptions(rawValue: optsRaw).contains(.shouldResume)
        self?.channel?.invokeMethod("onInterruptionEnded", arguments: shouldResume)
      @unknown default:
        break
      }
    }
    observerTokens.append(intToken)
  }
}
