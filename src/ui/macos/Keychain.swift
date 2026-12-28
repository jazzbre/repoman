import AppKit
import Security

func keychain(_ message: Payload) -> Any? {
    autoreleasepool {
        var query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword, kSecAttrService as String: "com.ambits.RepoMan.ssh",
        ]
        func failure(_ status: OSStatus) -> String {
            SecCopyErrorMessageString(status, nil) as String? ?? "Keychain error \(status)"
        }
        var result: CFTypeRef?
        if message.string(0) == "keys" {
            query[kSecMatchLimit as String] = kSecMatchLimitAll
            query[kSecReturnAttributes as String] = true
            let status = SecItemCopyMatching(query as CFDictionary, &result)
            if status == errSecItemNotFound { return [String]() }
            guard status == errSecSuccess, let keys = result as? [[String: Any]] else { return failure(status) }
            return keys.compactMap { $0[kSecAttrAccount as String] as? String }.sorted()
        }
        let path = message.string(1)
        query[kSecAttrAccount as String] = path
        if message.string(0) == "forget" {
            let status = SecItemDelete(query as CFDictionary)
            return status == errSecSuccess ? nil : failure(status)
        }
        var lookup = query
        lookup[kSecReturnData as String] = true
        if SecItemCopyMatching(lookup as CFDictionary, &result) == errSecSuccess, let data = result as? Data {
            return String(data: data, encoding: .utf8)
        }
        let app = NSApplication.shared
        app.setActivationPolicy(.accessory)
        app.activate(ignoringOtherApps: true)
        let alert = NSAlert()
        alert.messageText = "Unlock SSH Key"
        alert.informativeText = path
        let password = NSSecureTextField(frame: NSRect(x: 0, y: 30, width: 380, height: 24))
        let remember = NSButton(checkboxWithTitle: "Remember in Keychain", target: nil, action: nil)
        remember.sizeToFit()
        let accessory = NSView(frame: NSRect(x: 0, y: 0, width: 380, height: 58))
        accessory.addSubview(password)
        accessory.addSubview(remember)
        alert.accessoryView = accessory
        alert.window.initialFirstResponder = password
        alert.addButton(withTitle: "Unlock")
        alert.addButton(withTitle: "Cancel")
        guard alert.runModal() == .alertFirstButtonReturn else { return nil }
        if remember.state == .on {
            query[kSecValueData as String] = Data(password.stringValue.utf8)
            let status = SecItemAdd(query as CFDictionary, nil)
            if status != errSecSuccess {
                let error = NSAlert()
                error.messageText = "Could not save passphrase"
                error.informativeText = failure(status)
                error.runModal()
            }
        }
        return password.stringValue
    }
}
