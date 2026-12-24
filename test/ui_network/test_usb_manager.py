"""Exclusive storage blocks navigation until pre-handoff cancellation."""
import sys
from usb_fixture import check

check(sys.argv[1], ['oom', 'accepted', 'back', 'power', 'home', 'back-before', 'back-between', 'power-before',
                    'power-between', 'home-before', 'home-between', 'panel-before', 'panel-between',
                    'active', 'active-io', 'active-suspend', 'active-back', 'active-power', 'active-home',
                    'active-wait', 'active-eject', 'active-failed', 'active-sleep'])

check(sys.argv[2], ['unsupported'])
