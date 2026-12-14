import Flutter
import UIKit
import WebKit

@main
@objc class AppDelegate: FlutterAppDelegate, FlutterImplicitEngineDelegate {
  private let audioBridge = AudioBridge()
  private let coreMlBeatAnalyzer = CoreMLBeatAnalyzer()
  private var authChannel: FlutterMethodChannel?

  override func application(
    _ application: UIApplication,
    didFinishLaunchingWithOptions launchOptions: [UIApplication.LaunchOptionsKey: Any]?
  ) -> Bool {
    return super.application(application, didFinishLaunchingWithOptions: launchOptions)
  }

  func didInitializeImplicitFlutterEngine(_ engineBridge: FlutterImplicitEngineBridge) {
    GeneratedPluginRegistrant.register(with: engineBridge.pluginRegistry)
    if let registrar = engineBridge.pluginRegistry.registrar(forPlugin: "BetterYtmNativeBridge") {
      let messenger = registrar.messenger()
      audioBridge.register(with: messenger)
      coreMlBeatAnalyzer.register(with: messenger)

      let ch = FlutterMethodChannel(name: "com.betterytm/auth_webview", binaryMessenger: messenger)
      ch.setMethodCallHandler { call, result in
        if call.method == "getGoogleCookies" {
          DispatchQueue.main.async {
            WKWebsiteDataStore.default().httpCookieStore.getAllCookies { cookies in
              let filtered = cookies.filter { c in
                let d = c.domain.lowercased()
                return d.contains("youtube.com") || d.contains("google.com")
              }
              let header = filtered.map { "\($0.name)=\($0.value)" }.joined(separator: "; ")
              result(header)
            }
          }
        } else {
          result(FlutterMethodNotImplemented)
        }
      }
      self.authChannel = ch
    }
  }
}
