# Manual smoke test (requires sudo)

S=/var/run/exitguard.sock

1. Install: `./scripts/dev-install.sh`
   Then `sudo launchctl print system/com.exitguard.daemon | grep state` -> `state = running`.
   Log: `tail /var/log/exitguard.log` -> `exitguardd: started`.

2. Status: `echo '{"type":"status"}' | nc -U $S` -> JSON containing `"state":"disabled"`.

3. Configure and enable:
   ```
   echo '{"type":"set_services","ids":["chatgpt"]}' | nc -U $S    # {"type":"ok"}
   echo '{"type":"set_countries","codes":["GB"]}' | nc -U $S      # {"type":"ok"}
   echo '{"type":"set_enabled","enabled":true}' | nc -U $S        # {"type":"ok"}
   sleep 6; echo '{"type":"status"}' | nc -U $S
   ```
   With the VPN connected via GB: `"state":"allowed"`, `"loc":"GB"`.
   `sudo pfctl -a exitguard -sr` shows the Allowed rules;
   `sudo pfctl -a exitguard -t eg_v4 -T show` lists IPs.
   Bad input: `{"type":"set_services","ids":["nope"]}` and `{"type":"set_countries","codes":["gb"]}` -> `{"type":"error",...}`.

4. Kill test: `while true; do curl -s -o /dev/null -w '%{http_code}\n' https://chatgpt.com; done`,
   then quit OpenVPN Connect. Output switches to `000` within ~1 s;
   `curl https://example.com` still works.

5. Uninstall: `echo '{"type":"uninstall"}' | nc -U $S` -> `{"type":"ok"}`.
   Then `sudo pfctl -sr | grep exitguard` -> nothing; these are gone:
   `/Library/Application Support/ExitGuard`, `/var/run/exitguard.sock`,
   `/Library/LaunchDaemons/com.exitguard.daemon.plist`,
   `/Library/PrivilegedHelperTools/com.exitguard.daemon`;
   `sudo launchctl print system/com.exitguard.daemon` fails (job removed).
