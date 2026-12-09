import base64, json, os, socket, subprocess, sys, threading
from pathlib import Path
import paramiko

root = Path(sys.argv[1])
host = paramiko.ECDSAKey.generate()
allowed = (root / "fixture key.pub").read_text().split()[1]
listener = socket.socket()
listener.bind(("127.0.0.1", 0))
listener.listen(8)
port = listener.getsockname()[1]
(root / "hosts").write_text("[127.0.0.1]:{} {} {}\n".format(port, host.get_name(), host.get_base64()))
(root / "port").write_text(str(port))

class Fixture(paramiko.ServerInterface):
    def __init__(self):
        self.started = threading.Event()
    def get_allowed_auths(self, username):
        return "publickey"
    def check_auth_publickey(self, username, key):
        return paramiko.AUTH_SUCCESSFUL if key.get_base64() == allowed else paramiko.AUTH_FAILED
    def check_channel_request(self, kind, chanid):
        return paramiko.OPEN_SUCCEEDED if kind == "session" else paramiko.OPEN_FAILED_ADMINISTRATIVELY_PROHIBITED
    def check_channel_exec_request(self, channel, command):
        if command.startswith(b"git-upload-pack "):
            self.command = ["git", "upload-pack", str(root / "server.git")]
        elif command.startswith(b"svnserve "):
            self.command = ["svnserve", "-t", "--tunnel-user=test", "-r", str(root)]
        else:
            return False
        self.started.set()
        return True

def serve(client):
    transport = paramiko.Transport(client)
    try:
        handler = Fixture()
        transport.add_server_key(host)
        transport.start_server(server=handler)
        channel = transport.accept(30)
        if channel is None or not handler.started.wait(10):
            return
        child = subprocess.Popen(handler.command, stdin=subprocess.PIPE, stdout=subprocess.PIPE)
        def receive():
            try:
                while True:
                    data = channel.recv(32768)
                    if not data:
                        break
                    child.stdin.write(data)
                    child.stdin.flush()
            except (OSError, EOFError):
                pass
            finally:
                child.stdin.close()
        threading.Thread(target=receive, daemon=True).start()
        while True:
            data = os.read(child.stdout.fileno(), 32768)
            if not data:
                break
            channel.sendall(data)
        channel.send_exit_status(child.wait())
        channel.shutdown_write()
    finally:
        transport.close()

while True:
    client, _ = listener.accept()
    threading.Thread(target=serve, args=(client,), daemon=True).start()
