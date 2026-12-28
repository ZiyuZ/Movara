"""Illustrative registrations shared by the plate atlas and rank displays."""


def registrations(name, base):
    bus = name == 'HigerA10'
    suffix = base[-1:] if bus else ''
    number = base[:-1] if bus else base
    return [number[:-3] + f'{(int(number[-3:]) + row * 237) % 1000:03d}' + suffix for row in range(8)]
