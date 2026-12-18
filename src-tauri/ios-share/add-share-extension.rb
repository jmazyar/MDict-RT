# Adds the Share extension to the iOS project that `tauri ios init` generates.
# Run from the repository root after `tauri ios init`, then regenerate with XcodeGen.
require "yaml"

spec_path = "src-tauri/gen/apple/project.yml"
spec = YAML.load_file(spec_path)
targets = spec.fetch("targets")
app_name, app = targets.find { |_, target| target["type"] == "application" && target["platform"] == "iOS" }
abort "No iOS application target in #{spec_path}" unless app

bundle = app.dig("settings", "base", "PRODUCT_BUNDLE_IDENTIFIER") || "com.dictr.mdictrust"
deployment = app["deploymentTarget"] || spec.dig("options", "deploymentTarget", "iOS") || "15.0"

# The extension's version must match the app's, or App Store uploads warn about it.
versions = %w[CFBundleShortVersionString CFBundleVersion].to_h { |key| [key, app.dig("info", "properties", key)] }.compact

targets["ShareExtension"] = {
  "type" => "app-extension",
  "platform" => "iOS",
  "deploymentTarget" => deployment,
  "sources" => [{ "path" => "../../ios-share", "excludes" => ["*.rb"] }],
  "info" => {
    "path" => "ShareExtension/Info.plist",
    "properties" => {
      "CFBundleDisplayName" => "MDict-RT",
      "NSExtension" => {
        "NSExtensionPointIdentifier" => "com.apple.share-services",
        "NSExtensionPrincipalClass" => "$(PRODUCT_MODULE_NAME).ShareViewController",
        "NSExtensionAttributes" => {
          "NSExtensionActivationRule" => { "NSExtensionActivationSupportsText" => true },
        },
      },
    }.merge(versions),
  },
  "settings" => {
    "base" => {
      "PRODUCT_BUNDLE_IDENTIFIER" => "#{bundle}.share",
      "SWIFT_VERSION" => "5.0",
      "TARGETED_DEVICE_FAMILY" => "1,2",
    },
  },
}
dependencies = (app["dependencies"] ||= [])
unless dependencies.any? { |dependency| dependency["target"] == "ShareExtension" }
  dependencies << { "target" => "ShareExtension", "embed" => true }
end

File.write(spec_path, spec.to_yaml)
puts "Added ShareExtension to #{app_name}"
