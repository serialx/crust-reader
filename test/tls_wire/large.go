// Serve one accepted loopback socket. Go ignores max_fragment_length, unlike
// OpenSSL, so one Write exercises the reader's full-record input buffer.
package main

import (
	"bufio"
	"bytes"
	"crypto/tls"
	"encoding/binary"
	"encoding/json"
	"net"
	"os"
	"time"
)

type observed struct {
	net.Conn
	max int
}

func (c *observed) Write(p []byte) (int, error) {
	for data := p; len(data) >= 5; {
		n := int(binary.BigEndian.Uint16(data[3:5]))
		if n+5 > len(data) {
			break
		}
		if data[0] == 23 && n > c.max {
			c.max = n
		}
		data = data[5+n:]
	}
	return c.Conn.Write(p)
}

func check(err error) {
	if err != nil {
		panic(err)
	}
}

func main() {
	socket, err := net.FileConn(os.Stdin)
	check(err)
	defer socket.Close()
	check(socket.SetDeadline(time.Now().Add(5 * time.Second)))
	cert, err := tls.LoadX509KeyPair("cert.pem", "key.pem")
	check(err)
	raw := &observed{Conn: socket}
	conn := tls.Server(raw, &tls.Config{Certificates: []tls.Certificate{cert}, DynamicRecordSizingDisabled: true, SessionTicketsDisabled: true})
	check(conn.Handshake())
	r := bufio.NewReader(conn)
	for {
		line, err := r.ReadString('\n')
		check(err)
		if line == "\r\n" {
			break
		}
	}
	_, err = conn.Write(append([]byte("HTTP/1.1 200 OK\r\nContent-Length: 18000\r\n\r\n"), bytes.Repeat([]byte("x"), 18000)...))
	check(err)
	state := conn.ConnectionState()
	check(json.NewEncoder(os.Stdout).Encode([]any{tls.VersionName(state.Version), tls.CipherSuiteName(state.CipherSuite), state.DidResume, raw.max}))
}
