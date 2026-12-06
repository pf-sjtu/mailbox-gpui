#!/usr/bin/env python
# -*- coding: utf-8 -*-
"""程序化生成 200 段虚构中文邮件体裁校准文本（design.md D8 校准集）。

所有姓名/机构/地址/号码均为程序拼装的虚构数据，不含真实个人信息。
身份证校验位与银行卡 Luhn 均按算法生成合法值，保证量化校准时
规则层/模型看到的分布接近真实输入。

输出：calib/texts/calib_000.txt ... calib_199.txt
用法：uv run python calib/gen_calib.py
"""

import random
import sys
from pathlib import Path

sys.stdout.reconfigure(encoding="utf-8", errors="replace")

OUT_DIR = Path(__file__).resolve().parent / "texts"
N_SAMPLES = 200
SEED = 20260901

SURNAMES = "王李张刘陈杨黄赵吴周徐孙马朱胡郭何林罗郑梁谢宋唐许韩冯邓曹彭"
GIVEN = ["伟", "芳", "娜", "敏", "静", "磊", "洋", "艳", "勇", "军", "杰", "涛",
         "明", "超", "秀英", "雪", "晨", "子涵", "雨桐", "一诺", "建华", "国庆"]
CITIES = ["北京", "上海", "广州", "深圳", "杭州", "成都", "武汉", "西安", "南京", "苏州"]
STREETS = ["青云路", "望江路", "梧桐街", "白鹭洲大道", "临溪路", "荷风巷",
           "晨曦大街", "远山南路", "柳岸北路", "星河湾大道"]
ORGS = ["杭州云杉科技有限公司", "北京晨曦数据服务有限公司", "深圳市蓝湾智造集团",
        "上海临溪生物医药股份公司", "成都白鹭文化传播有限公司", "广州南屿物流有限公司",
        "南京紫金软件研究院", "武汉东湖新能源集团", "苏州河畔精密仪器有限公司",
        "西安古城文旅发展股份公司"]
DOMAINS = ["example.com", "mail.example.cn", "corp.example.com", "service.example.org",
           "notice.example.net"]

GREETINGS = ["尊敬的{person}：", "{person}您好：", "各位同事：", "您好，"]
BODIES = [
    "关于{topic}的进展，请{person}（电话 {phone}）在本周五前确认。相关材料请寄往{addr}。",
    "兹证明{person}（身份证号 {idcard}）系我司{org}员工，特此说明。如需核实请联系 {phone}。",
    "您的订单已发货，收件人{person}，地址{addr}，联系电话 {phone}。物流详情见 {url}。",
    "请将报销款汇入{person}名下银行卡 {bankcard}，开户行信息详见附件。发票抬头为{org}。",
    "会议改期通知：请{person}与{org}对接人联系，邮箱 {email}，电话 {phone}。",
    "系统检测到账户 {email} 异地登录，若非本人操作请访问 {url} 冻结，或致电 {phone}。",
    "{person}先生/女士，您在{org}的预约已确认，地址{addr}，凭身份证 {idcard} 办理。",
    "本邮件由{org}系统自动发出，工单联系人{person}，邮箱 {email}，勿直接回复。",
    "请于月底前将合同盖章件寄回{addr}，收件人{person}。咨询电话 {phone}，详情 {url}。",
    "感谢您注册{org}会员，账号 {email}，客服热线 {phone}，退订请点击 {url}。",
]
TOPICS = ["年度审计", "设备采购", "社保转移", "产品验收", "场地租赁", "发票开具",
          "数据迁移", "入职手续", "项目验收", "资质年审"]
SIGNATURES = ["{org} 行政部", "{person}\n{org}", "此致\n敬礼", "{person} 敬上"]


def make_phone(rng: random.Random) -> str:
    """虚构手机号：13x/15x/18x 段。"""
    prefix = rng.choice(["138", "139", "150", "152", "158", "159", "186", "188", "176"])
    return prefix + "".join(rng.choices("0123456789", k=8))


def make_idcard(rng: random.Random) -> str:
    """生成校验位合法的虚构 18 位身份证（前 6 位用虚构区划 990xxx）。"""
    weights = [7, 9, 10, 5, 8, 4, 2, 1, 6, 3, 7, 9, 10, 5, 8, 4, 2]
    check = "10X98765432"
    body = ("9901%02d" % rng.randint(0, 99)
            + "%04d%02d%02d" % (rng.randint(1960, 2005),
                                rng.randint(1, 12), rng.randint(1, 28))
            + "%03d" % rng.randint(0, 999))
    total = sum(int(d) * w for d, w in zip(body, weights))
    return body + check[total % 11]


def make_bankcard(rng: random.Random) -> str:
    """生成 Luhn 合法的虚构银行卡号（16-19 位，BIN 用 9 开头保留段）。"""
    body = "9" + "".join(rng.choices("0123456789", k=rng.choice([14, 15, 16, 17])))
    total = 0
    # reversed(body+"0")：index 0 是占位校验位，payload 落在 1,2,3,…；
    # Luhn 规则要求对奇数位（1,3,5,…）翻倍。
    for i, ch in enumerate(reversed(body + "0")):
        d = int(ch)
        if i % 2 == 1:
            d *= 2
            d = d - 9 if d > 9 else d
        total += d
    check_digit = (10 - total % 10) % 10
    return body + str(check_digit)


def make_person(rng: random.Random) -> str:
    return rng.choice(SURNAMES) + rng.choice(GIVEN)


def make_addr(rng: random.Random) -> str:
    return (rng.choice(CITIES) + rng.choice(["市辖区", "高新区", "经开区"])
            + rng.choice(STREETS) + str(rng.randint(1, 999)) + "号"
            + rng.choice(["", f"{rng.randint(1,30)}栋{rng.randint(101,2504)}室"]))


def make_email(rng: random.Random, person: str) -> str:
    local = rng.choice(["user", "notice", "hr", "admin", "noreply", person])
    # 中文 local 不合法，兜底转拼音式虚构串
    if any(ord(c) > 127 for c in local):
        local = "u" + str(rng.randint(1000, 9999))
    suffix = rng.choice(["", str(rng.randint(1, 99))])
    return f"{local}{suffix}@{rng.choice(DOMAINS)}"


def make_url(rng: random.Random) -> str:
    return (rng.choice(["https", "http"]) + "://" + rng.choice(DOMAINS)
            + "/" + rng.choice(["track", "notice", "u", "detail", "verify"])
            + "/" + "".join(rng.choices("abcdefghijklmnopqrstuvwxyz0123456789", k=8)))


def gen_one(rng: random.Random) -> str:
    person = make_person(rng)
    fields = {
        "person": person,
        "org": rng.choice(ORGS),
        "phone": make_phone(rng),
        "idcard": make_idcard(rng),
        "bankcard": make_bankcard(rng),
        "addr": make_addr(rng),
        "email": make_email(rng, person),
        "url": make_url(rng),
        "topic": rng.choice(TOPICS),
    }
    parts = [
        rng.choice(GREETINGS).format(**fields),
        rng.choice(BODIES).format(**fields),
        rng.choice(BODIES).format(**{**fields, "person": make_person(rng)}),
        rng.choice(SIGNATURES).format(**fields),
    ]
    return "\n".join(parts)


def main() -> int:
    rng = random.Random(SEED)
    OUT_DIR.mkdir(parents=True, exist_ok=True)
    # 清理旧产物，保证数量准确
    for f in OUT_DIR.glob("calib_*.txt"):
        f.unlink()
    for i in range(N_SAMPLES):
        text = gen_one(rng)
        (OUT_DIR / f"calib_{i:03d}.txt").write_text(text, encoding="utf-8")
    print(f"[完成] 生成 {N_SAMPLES} 段校准文本 -> {OUT_DIR}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
