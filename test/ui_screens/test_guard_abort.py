"""The GET must follow peer close, and must itself prove absence."""
from io import BytesIO
import socket
import unittest
from unittest.mock import MagicMock, patch

import guard_pair


class AbortedPut(unittest.TestCase):
    def requests(self, status=404, body=b'Not Found', *, stall=None):
        events = []
        self.events = events

        def connect(address, timeout):
            self.assertEqual(address, ('127.0.0.1', 18080))
            self.assertTrue(0 < timeout <= 8)
            client = MagicMock()
            client.__enter__.return_value = client

            def send(data):
                request = data.split(b' HTTP/')[0]
                events.append(request)
                if request == b'PUT /incomplete.txt':
                    client.shutdown.side_effect = lambda how: events.append(('shutdown', how))

                    def receive(size):
                        if stall == 'PUT':
                            raise TimeoutError
                        events.append('peer close')
                        return b''
                    client.recv.side_effect = receive
                    return
                code, answer = (status, body) if request == b'GET /incomplete.txt' else (
                    404 if request.startswith(b'GET') else 411, b'Not Found')
                if stall == 'GET':
                    client.makefile.return_value.readline.side_effect = TimeoutError
                else:
                    head = f'HTTP/1.1 {code} Result\r\nContent-Length: {len(answer)}\r\n\r\n'
                    client.makefile.return_value = BytesIO(head.encode() + answer)

            client.sendall.side_effect = send
            return client

        with patch.object(guard_pair.socket, 'create_connection', side_effect=connect):
            guard_pair.web_requests(18080)

    def test_wait_for_close_before_get(self):
        self.requests()
        self.assertEqual(self.events, [b'PUT /incomplete.txt', ('shutdown', socket.SHUT_WR), 'peer close',
                                       b'GET /incomplete.txt', b'PUT /chunk.txt', b'GET /chunk.txt',
                                       b'POST /upload', b'GET /chunk.txt'])

    def test_no_close_or_no_answer_fails_without_a_retry(self):
        for stall in ('PUT', 'GET'):
            with self.subTest(stall=stall), self.assertRaises(TimeoutError):
                self.requests(stall=stall)
            self.assertEqual(self.events.count(b'GET /incomplete.txt'), int(stall == 'GET'))

    def test_present_file_fails(self):
        with self.assertRaisesRegex(ValueError, 'expected 404, got 200'):
            self.requests(status=200)

    def test_wrong_404_body_fails(self):
        with self.assertRaisesRegex(ValueError, 'body'):
            self.requests(body=b'other error')
