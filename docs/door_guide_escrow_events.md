# คู่มือหน้างาน: เช็กอินงานที่มีมัดจำ USDC (escrow)

สำหรับคนที่ยืนสแกนหน้างาน อ่านจบในห้านาที ส่วนท้ายมีค่าเฉพาะของงานกินข้าว
19 ธ.ค. 2026

## กฎข้อเดียวที่ห้ามพลาด

**คนที่จ่ายมัดจำเป็น USDC ต้องถูก "Mark Checked In On-Chain" ด้วยกระเป๋า
organizer ก่อนงานจบ** (เวลาจบตามที่ตั้งในงาน)

- โปรแกรม escrow บน chain ไม่ยอมให้ mark หลังเวลางานจบ (error `EventEnded`,
  custom 16) ตรวจกับโปรแกรมที่ deploy อยู่จริงบน devnet แล้วเมื่อ 2026-12-16
  ด้วยการจำลองธุรกรรม
- คนที่ mark แล้ว ถอนมัดจำคืนได้ทุกเมื่อหลังงานจบ
- คนที่ไม่ได้ mark จะนับเป็น "ไม่มา" บน chain ถอนคืนได้แค่ช่วงหลังงานจบจนถึง
  refund deadline หลังจากนั้นเงินค้างใน escrow (และเราไม่กด Claim Forfeited)
- เช็กอินในระบบ (หน้าจอขึ้น "Checked In!") **ไม่ใช่** การ mark บน chain
  เป็นคนละขั้นตอนกัน

## ก่อนวันงาน

1. ตกลงว่าใครสแกน ต้อง login ด้วยอีเมลที่อยู่ใน organizer หรือ staff ของงาน
   (หรือ super admin) ไม่งั้นหน้าสแกนจะขึ้น "No access to this event"
2. ตกลงว่าเครื่องไหนถือกระเป๋า organizer (Phantom ตั้งเป็น **Devnet**) มีทางเลือก:
   - **Android + Chrome**: Phantom ขึ้นให้เลือกเอง (Mobile Wallet Adapter)
   - **iPhone**: Safari มองไม่เห็นกระเป๋า ต้องเปิดหน้า `/staff` จาก browser ใน
     แอป Phantom (ยังไม่ได้ทดสอบกล้องสแกนในนั้น ถ้ากล้องไม่ทำงานให้ใช้ค้นชื่อแทน)
   - **โน้ตบุ๊ก + Phantom extension**: ชัวร์ที่สุดสำหรับขั้น sign ใช้คู่กับมือถือ
     ที่สแกน
3. เช็กว่ากระเป๋า organizer มี SOL บน devnet สำหรับค่าธรรมเนียม (หลักร้อยคน
   ใช้ไม่ถึง 0.01 SOL)
4. ถ้าทำได้ ซ้อมหนึ่งรอบบน staging: เช็กอิน แล้ว mark on-chain ให้ขึ้น
   "On-Chain Check-In confirmed!"
5. เปิดหน้า `/staff` เลือกงานไว้ก่อนออกจากบ้าน หน้าสแกนจะเก็บรายชื่อไว้ในเครื่อง
   ใช้ได้แม้ไม่มีสัญญาณ

## ที่หน้างาน: ทีละคน

1. เปิด `https://bethere.solana-thailand.workers.dev/staff` แล้วเลือกงานที่แถบบน
2. สแกน QR บนตั๋วของผู้เข้าร่วม (หรือกด **Enter manually** แล้วค้นชื่อ)
3. หน้าจอขึ้น **Checked In!** = เข้างานได้
4. ถ้าคนนี้จ่าย USDC: กด **Mark Checked In On-Chain**
   - หน้า **On-Chain Check-In**: เลือกกระเป๋า (Phantom)
   - หน้า **Ready to Sign**: ดูว่าที่อยู่กระเป๋าตรงกับ organizer แล้วกด
     **Sign On-Chain Check-In** แล้วอนุมัติใน Phantom
   - รอจนขึ้น **On-Chain Check-In confirmed!**
5. กด **Scan Another** ไปคนถัดไป

ถ้ากด Mark On-Chain กับคนที่จ่าย THB หรือได้ที่นั่งฟรี จะขึ้น error ว่าไม่มี
wallet (`no wallet address` / `no deposit found`) เป็นเรื่องปกติ ไม่ต้องทำอะไร

**ต้อง sign ทันทีบนหน้า Checked In! ห้ามข้าม** ปุ่ม Mark Checked In On-Chain
มีแค่บนหน้านี้หน้าเดียว ถ้าสแกนซ้ำจะขึ้น **Already Checked In** ซึ่งไม่มีปุ่มนี้
และในแอปไม่มีที่อื่นให้ mark ย้อนหลัง (ปุ่ม Undo มีแค่ 30 วินาทีหลังเช็กอิน
ถ้า Undo ทันก็เช็กอินใหม่แล้ว mark ได้) คนจ่าย USDC จึงควรเข้าแถวที่เครื่องที่ถือ
กระเป๋า organizer

ถ้าพลาด mark ใครไป: บอกคนนั้นให้กดปุ่ม **Claim Refund** ในหน้ามัดจำ (เปิดจากหน้าตั๋ว) **หลังงานจบ ภายใน
refund deadline** (คนที่ไม่ได้ mark ถอนได้แค่ช่วงนี้) แล้วจดชื่อไว้แจ้ง organizer

## เมื่อมีปัญหา

| เห็นอะไร | ทำอะไร |
|---|---|
| **No connection: on the list** | ปล่อยเข้าได้ กด **Let in, record later** ระบบบันทึกให้เมื่อสัญญาณกลับมา **แต่คนจ่าย USDC ที่เข้าแบบนี้จะ mark on-chain จากแอปไม่ได้อีก** ถ้าเป็นไปได้ให้รอสัญญาณแล้วเช็กอินปกติ ถ้ารอไม่ได้ ให้ใช้ทางสำรองด้านบน (กด Claim Refund เองหลังงานจบภายใน refund deadline) |
| **No connection: already checked in** / **Already let in on this phone** | ตั๋วนี้เช็กอินไปแล้ว ดูหน้าคนให้ตรงก่อนปล่อยเข้า |
| **Attendee not found** | ให้เปิดตั๋วจากลิงก์ในอีเมลหรือในหน้างาน แล้วสแกนใหม่ หรือค้นชื่อ |
| คนไม่มี QR (ยังไม่ได้วางมัดจำ) | ให้เปิดหน้างานบนมือถือ แล้ววางมัดจำ ถ้าไม่มี USDC ทดสอบ หน้ามัดจำมีปุ่ม "รับ USDC ทดสอบฟรี" (ใช้เวลาไม่กี่นาที) หรือ organizer ตัดสินใจรับเป็น walk-in |
| **No Solana wallet detected** | เครื่องนี้ไม่มีกระเป๋า ใช้เครื่องที่ถือกระเป๋า organizer (ดู "ก่อนวันงาน" ข้อ 2) |
| **Transaction would fail: ...** ตอน sign | ถ้าเลยเวลางานจบแล้ว mark ไม่ได้อีก ถ้ายังไม่จบ ดูว่า Phantom ตั้งเป็น Devnet และเป็นกระเป๋า organizer |
| **Session expired: log in again** | login ใหม่ด้วย Google แล้วเลือกงานอีกครั้ง |
| คนที่ไม่ได้ลงทะเบียน | **Register Walk-in Attendee** ใส่ชื่อกับอีเมล ระบบออก QR ให้ |

## งานกินข้าว Solana Dev TH — เสาร์ 19 ธ.ค. 2026

- สถานที่: SHABU LAB SAMYAN
- เวลางาน 11:30–13:30 (เวลาไทย)
- **mark on-chain ได้ถึง 13:30 เท่านั้น** (ค่าบน chain: `event_end` 13:30,
  `refund_deadline` 14:30 คือคนที่ไม่ได้ mark ถอนคืนได้แค่ 13:30–14:30)
- มัดจำ 1 USDC (devnet) ใน escrow `Hv33PKkcRtbANTcM5ttMsBb2cNntGjhNK2WvCFPUVq2v`
- กระเป๋า organizer: `AqdrF1bMEayzZC72R7SxsC2KFqybT5rHPYswkFWe5Mkn`
  (หน้า Ready to Sign ต้องขึ้นที่อยู่ที่ขึ้นต้นด้วย `AqdrF1`)
- สถานะ ณ 2026-12-16: ลงทะเบียน 9 คน มี QR 4 คน (จ่าย USDC 3 คน ที่นั่งฟรี 1
  คน) ยังไม่มี QR 5 คน escrow มี 3 USDC ตรงกับคนที่จ่ายแล้ว
- หลังงาน: คนที่ mark แล้วกดปุ่ม **Claim Refund** ในหน้ามัดจำ (เปิดจากหน้าตั๋ว) ได้ตั้งแต่ 13:30 ไม่มีกำหนด
  คนที่พลาด mark ต้องถอนภายใน **13:30–14:30** เท่านั้น
  **ห้ามกด Claim Forfeited**
