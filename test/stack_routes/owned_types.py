"""Compare DWARF layouts of arguments, results and locals, including inlined scopes."""

from hashlib import sha256
from pathlib import Path
import re
import shutil
import subprocess


def inherited(die, attribute):
    """Concrete instances can put the type or declaration on an abstract DIE."""
    while attribute not in die.attributes:
        link = next((key for key in ("DW_AT_abstract_origin", "DW_AT_specification")
                     if key in die.attributes), None)
        if not link:
            return None
        die = die.get_DIE_from_attribute(link)
    return die


def value(die, key):
    attr = die.attributes.get("DW_AT_" + key)
    if attr is None:
        return None
    return attr.value.decode(errors="replace") if isinstance(attr.value, bytes) else attr.value


def describe(die):
    """Stop at pointers. Include all by-value fields, array lengths and variant payloads."""
    description = [die.tag, *(value(die, key) for key in (
        "name", "byte_size", "alignment", "encoding", "data_member_location", "bit_size", "bit_offset",
        "data_bit_offset", "count", "upper_bound", "lower_bound", "discr_value", "calling_convention",
    ))]
    if die.tag in ("DW_TAG_pointer_type", "DW_TAG_reference_type", "DW_TAG_rvalue_reference_type"):
        return description
    if value(die, "declaration"):
        raise ValueError("incomplete value type")
    if "DW_AT_type" in die.attributes:
        description.append(describe(die.get_DIE_from_attribute("DW_AT_type")))
    for child in die.iter_children():
        if child.tag in ("DW_TAG_member", "DW_TAG_inheritance", "DW_TAG_variant", "DW_TAG_variant_part",
                         "DW_TAG_subrange_type", "DW_TAG_formal_parameter"):
            description.append(describe(child))
    return description


def variables(scope):
    for child in scope.iter_children():
        if child.tag in ("DW_TAG_variable", "DW_TAG_formal_parameter", "DW_TAG_inlined_subroutine"):
            yield child
        if child.has_children and child.tag in ("DW_TAG_lexical_block", "DW_TAG_inlined_subroutine"):
            yield from variables(child)


class Types:
    """Optional tools: without complete type evidence no frame can earn layout."""

    def __init__(self, elf):
        self.elf = elf
        self.tool = shutil.which("llvm-dwarfdump")
        if not self.tool and Path("/opt/homebrew/opt/llvm/bin/llvm-dwarfdump").is_file():
            self.tool = "/opt/homebrew/opt/llvm/bin/llvm-dwarfdump"
        try:
            from elftools.elf.elffile import ELFFile
        except ImportError:
            self.tool = None
        if self.tool:
            with elf.open("rb") as stream:
                self.debug = ELFFile(stream).get_dwarf_info()

    def definition(self, sub):
        owner = inherited(sub, "DW_AT_decl_file")
        if not owner:
            return None
        program = self.debug.line_program_for_CU(owner.cu)
        # DWARF 5 changed both tables to zero-based indexing.
        first = int(program["version"] < 5)
        index = value(owner, "decl_file")
        if index < first:
            return None
        file = program["file_entry"][index - first]
        if file.dir_index < first:
            return file.name.decode(errors="replace")
        directory = program["include_directory"][file.dir_index - first]
        return (directory + b"/" + file.name).decode(errors="replace")

    def inventory(self, pc):
        if not self.tool:
            return dict(issue="need llvm-dwarfdump and pyelftools")
        result = subprocess.run([self.tool, "--lookup=0x" + pc, self.elf],
                                text=True, errors="replace", capture_output=True)
        offsets = re.findall(r"^(0x[0-9a-f]+):\s+DW_TAG_subprogram", result.stdout, re.M)
        if result.returncode or len(offsets) != 1:
            return dict(issue="missing or ambiguous subprogram")
        try:
            sub = self.debug.get_DIE_from_refaddr(int(offsets[0], 16))
            definition = self.definition(sub)
            layouts = {}
            abi = [value(sub, "calling_convention")]
            for var in (sub, *variables(sub)):
                source = inherited(var, "DW_AT_type")
                if source is None:
                    if var.tag in ("DW_TAG_variable", "DW_TAG_formal_parameter"):
                        return dict(definition=definition, issue="untyped variable")
                    continue
                target = source.get_DIE_from_attribute("DW_AT_type")
                signature = sha256(repr(describe(target)).encode()).hexdigest()
                key = value(target, "name") or target.tag
                layouts.setdefault(key, set()).add(signature)
                if var is sub or (var.tag == "DW_TAG_formal_parameter" and var.get_parent() is sub):
                    abi.append((var.tag, signature))
            if not layouts:
                return dict(definition=definition, issue="no value types")
            if not definition:
                return dict(issue="missing definition")
            return dict(definition=definition, abi=abi,
                        layouts={key: sorted(values) for key, values in layouts.items()})
        except (ValueError, IndexError, KeyError, RecursionError) as error:
            return dict(issue=f"incomplete DWARF: {error}")
