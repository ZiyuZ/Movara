"""Verify XML diagnostics independently of the scene CLI and XSD validator."""

import unittest
from collections import Counter
from pathlib import Path
from tempfile import TemporaryDirectory

from opendrive_checks import missing_records, semantic_issues


def audit(body):
    with TemporaryDirectory() as directory:
        path = Path(directory) / "input.xodr"
        path.write_text(f"<OpenDRIVE>{body}</OpenDRIVE>", encoding="utf-8")
        return list(semantic_issues(path))


def zone(width, offset="", base='<width sOffset="0" a="4" b="0" c="0" d="0"/>'):
    return audit(f"""
    <road id="8" length="60">
        <lanes layer="permanent">
            <laneSection s="0"><right><lane id="-1">{base}</lane></right></laneSection>
        </lanes>
        <lanes layer="temporary">{offset}
            <laneSection s="20" length="10">
                <right><lane id="-1">{width}</lane></right>
            </laneSection>
        </lanes>
    </road>""")


class OpenDriveChecks(unittest.TestCase):
    def test_report_independent_link_and_landing_failures_at_once(self):
        issues = audit("""
        <road id="a" length="20"><lanes>
          <laneSection s="0"><right>
            <lane id="-1" type="driving"/>
            <lane id="-3" type="walking"><link><successor id="-1"/></link></lane>
          </right></laneSection>
          <laneSection s="10"><right>
            <lane id="-1" type="curb"><link><predecessor id="-2"/></link></lane>
          </right></laneSection>
        </lanes></road>
        <road id="x" length="3"><lanes>
          <laneSection s="0"><left><lane id="1" type="walking"/></left></laneSection>
        </lanes></road>
        <junction id="1"><crossPath id="2" roadAtStart="a" roadAtEnd="a" crossingRoad="x">
          <startLaneLink s="22" from="-1" to="1"/>
          <endLaneLink s="3" from="-2" to="1"/>
        </crossPath></junction>""")
        indexed = {item["code"]: item for item in issues}
        self.assertEqual(len(issues), 6)
        self.assertEqual(indexed["lane_order"]["expected"], -2)
        self.assertEqual(indexed["lane_link_not_reciprocal"]["s"], 10)
        self.assertEqual(indexed["missing_lane"]["target"], -2)
        self.assertEqual(indexed["cross_path_lane_type"]["lane_type"], "curb")
        self.assertEqual(indexed["missing_cross_path_lane"]["end"], "end")
        self.assertEqual(indexed["landing_outside_road"]["s"], 22)

    def test_only_references_of_the_same_kind_can_resolve(self):
        issues = audit("""
        <road id="1" length="20"><link><successor elementType="road" elementId="9"/></link>
          <signals><signal id="5"><reference elementType="object" elementId="5"/></signal></signals>
        </road>
        <controller id="9"><control signalId="5"/></controller>
        <junction id="4"><controller id="8"/></junction>""")
        self.assertEqual(
            [(v["kind"], v["target"]) for v in issues],
            [("road", "9"), ("object", "5"), ("controller", "8")],
        )

    def test_width_peak_inside_interval_with_road_offset_and_section_start(self):
        # Temporary width at both ends fits. The right offset adds half a metre.
        issues = zone(
            '<width sOffset="0" a="3" b="0.4" c="-0.04" d="0"/>',
            '<laneOffset s="10" a="-0.5" b="0" c="0" d="0"/>',
        )
        self.assertEqual(len(issues), 1)
        self.assertEqual(issues[0]["s"], 25)
        self.assertAlmostEqual(issues[0]["excess"], 0.5)

    def test_cubic_extrema_and_breakpoints_at_the_end_of_a_short_work_zone(self):
        issues = zone(
            '<width sOffset="0" a="4" b="0" c="0" d="0"/><width sOffset="7" a="4" b="0" c="0.3" d="-0.1"/>'
        )
        self.assertEqual(len(issues), 1)
        self.assertEqual((issues[0]["start"], issues[0]["end"]), (27, 30))
        self.assertAlmostEqual(issues[0]["s"], 29)
        self.assertAlmostEqual(issues[0]["excess"], 0.4)

    def test_signed_right_border_matches_a_positive_width(self):
        self.assertEqual(
            zone(
                '<width sOffset="0" a="4" b="0" c="0" d="0"/>',
                base='<border sOffset="0" a="-4" b="0" c="0" d="0"/>',
            ),
            [],
        )

    def test_temporary_lane_requires_a_predecessor_on_an_active_layer(self):
        ref = '<link><predecessor layer="temporary" id="-1"/></link>'
        width = '<width sOffset="0" a="4" b="0" c="0" d="0"/>'
        (issue,) = zone(ref + width)
        self.assertEqual(issue["code"], "missing_temporary_contacts")
        self.assertEqual(issue["missing_pairs"], [(-1, -1)])
        self.assertEqual(zone(ref.replace("temporary", "permanent") + width), [])

    def test_a_single_surviving_tunnel_cannot_mask_three_lost_spans(self):
        path = "OpenDRIVE/road/objects/tunnel"
        (issue,) = missing_records(Counter({path: 4}), Counter({path: 1}))
        self.assertEqual((issue["input"], issue["output"]), (4, 1))

    def test_missing_object_physical_anchor_and_group_members(self):
        issues = audit("""<road id="2">
            <objects><objectReference id="sign"/></objects>
            <signals><signal id="3"><positionRoad roadId="9"/></signal></signals>
            </road><junctionGroup id="7"><junctionReference junction="11"/></junctionGroup>""")
        self.assertEqual({v["target"] for v in issues}, {"sign", "9", "11"})

    def test_malformed_inputs_return_a_finding(self):
        for body in ["<road>", '<road id="1"><lanes layer="temporary"/></road>']:
            self.assertEqual(audit(body)[0]["code"], "invalid_input")


if __name__ == "__main__":
    unittest.main()
