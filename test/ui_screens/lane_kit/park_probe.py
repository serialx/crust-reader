"""Locate the call to skip and the null check to resume at in the recovery probe."""
import re
import subprocess


# The compiler can inline the reader book allocation or move it to a new owner.
# Accept a direct jal or the auipc/jalr pair. Skip the whole call sequence.
BOOK_ALLOCATION = re.compile(
    r'\bli\s+a0,276\n'
    r'\s*([0-9a-f]+):\s+(?:jal\s+|auipc\s+ra,[^\n]+\n\s*[0-9a-f]+:\s+jalr\s+)'
    r'[^\n]*<heap_caps_malloc>\n'
    r'\s*([0-9a-f]+):\s+beqz\s+a0,'
)


def book_allocation(disassembly):
    sites = BOOK_ALLOCATION.findall(disassembly)
    if len(sites) != 1:
        raise ValueError('Park recovery needs exactly one 276-byte reader book allocation '
                         f'(heap_caps_malloc followed by beqz a0), found {len(sites)}')
    return sites[0]


def recovery_addresses(elf):
    text = subprocess.check_output(['riscv32-esp-elf-objdump', '-d', '--no-show-raw-insn', elf], text=True)
    return book_allocation(text)
