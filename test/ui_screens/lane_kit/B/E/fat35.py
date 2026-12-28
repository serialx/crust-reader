def files35(case):
 yield from image_files(case/'run/card.img')


def image_files(image, *, seed_mtime=None):
 with image.open('rb' if seed_mtime is None else 'r+b') as f:
  def read(at,n):
   f.seek(at); return f.read(n)
  def intle(b):return int.from_bytes(b,'little')
  part=intle(read(454,4))*512
  boot=read(part,512)
  assert boot[82:87]==b'FAT32' and intle(boot[11:13])==512
  block=boot[13]*512
  fat=part+intle(boot[14:16])*512
  start=fat+intle(boot[36:40])*512*boot[16]
  def blocks(c):
   seen=set()
   while 2<=c<0xffffff8:
    assert c not in seen;seen.add(c)
    yield start+(c-2)*block
    c=intle(read(fat+4*c,4))&0xfffffff
  def visit(c,path):
   names=[]
   for at in blocks(c):
    for i in range(0,block,32):
     e=read(at+i,32)
     if e[0]==0:return
     if e[0]==229:names=[];continue
     if e[11]==15:
      names.insert(0,e[1:11]+e[14:26]+e[28:])
      continue
     if names:
      name=b''.join(names).decode('utf-16le').split('\0')[0].rstrip('\uffff')
     else:
      name='.'.join(p.decode('cp437').strip().lower() if e[12]&flag else p.decode('cp437').strip() for p,flag in [(e[:8],8),(e[8:11],16)]).rstrip('.')
     names=[]
     if e[0]==46 or e[11]&8:continue
     cluster=intle(e[20:22])*65536+intle(e[26:28])
     p=path+'/'+name
     if e[11]&16:yield from visit(cluster,p)
     else:
      if seed_mtime is not None:
       # Only on a freshly staged card, never on guest output.
       f.seek(at+i+22)
       f.write(seed_mtime)
      size=intle(e[28:32]);addrs=list(blocks(cluster))
      sectors={k for a in addrs for k in range(a//512,(a+block)//512)}
      data=b''.join(read(a,block) for a in addrs)[:size]
      assert len(data)==size
      yield p,data,sectors
  yield from visit(intle(boot[44:48]),'')


def stored_files(entries):
    """Hash every byte except the source time and dependent CRC of valid OVLF v1 files."""
    import hashlib
    import re
    import struct
    import zlib

    files = {}
    normalized = []
    for path, data, _ in entries:
        if re.fullmatch(r'/\.crosspoint/sleep_[0-9]+\.ovl', path) and len(data) >= 36:
            # xp-core/src/image/overlay.rs, Key::header and convert.
            magic, version, w, h, orientation, crop, key = struct.unpack_from('<4sHHHBBQ', data)
            if (magic == b'OVLF' and version == 1 and (w, h) in ((792, 528), (800, 480))
                    and orientation <= 3 and crop <= 1 and path == f'/.crosspoint/sleep_{key}.ovl'
                    and len(data) == 32 + w // 8 * 3 * h + 4
                    and zlib.crc32(data[:-4]) == int.from_bytes(data[-4:], 'little')):
                data = data[:24] + bytes(4) + data[28:-4] + bytes(4)
                normalized.append(path)
        files[path] = hashlib.sha256(data).hexdigest()
    result = {'files': files}
    if normalized:
        result['normalized_overlays'] = sorted(normalized)
    return result
