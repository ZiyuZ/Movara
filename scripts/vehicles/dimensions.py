"""Nominal dimensions of the GLB templates and test vehicles, in metres.

Keep these in sync with VehicleModel::dimensions in movara-core. The audit
compares the GLB metadata against both the simulation and this table.
"""

# Length, width excluding mirrors, height, wheelbase
MODELS = {
    'CaoCao60': (4.640, 1.870, 1.600, 2.760),
    'LavidaTaxi': (4.613, 1.765, 1.460, 2.610),
    'HigerA10': (10.490, 2.550, 3.300, 5.700),
    'QinPlusEV': (4.795, 1.837, 1.515, 2.718),
    'Model3': (4.720, 1.848, 1.442, 2.875),
    'ModelY': (4.797, 1.920, 1.624, 2.890),
    'Su7': (4.997, 1.963, 1.455, 3.000),
    'Passat': (4.948, 1.836, 1.469, 2.871),
    'Gl8': (5.219, 1.878, 1.805, 3.088),
    'D1': (4.390, 1.850, 1.650, 2.800),
    'Xingyuan': (4.135, 1.805, 1.570, 2.650),
}
