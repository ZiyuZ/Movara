---
title: Movara
description: Design streets, compare traffic signal timings and take the wheel in a traffic simulation that runs in your browser.
layout: home
markdownStyles: false
link: /demo/
headline: Traffic simulation and driving experiments
intro: Design a junction and watch traffic flow.
drive: Then drive through it yourself.
demo: Online demo
guide: User guide
guideLink: /docs/en/README.html
narrow: For the demo, use a window at least 960 pixels wide.
gallery: Driving scenes
previous: Previous image
next: Next image
pause: Pause slideshow
play: Play slideshow
slides:
  - image: avenue-dusk
    alt: Traffic approaching a city square at dusk, with pedestrians and parked bikes along the sidewalk
  - image: dusk
    alt: A driver's view down a city avenue at sunset
  - image: night
    alt: Approaching a crosswalk at night with a cyclist on the right
enlarge: Enlarge
scene:
  title: Hasselt · Dusartplein
  status: Preview
  text: Follow bus 20a into the centre of Hasselt, Belgium. Watch passengers board before the bus pulls out onto the N702.
  action: Explore the scene
  link: /docs/en/scenes/hasselt.html
  alt: Two buses at the island platform seen from Hasselt’s inner ring road
guides:
  - title: Design a junction
    text: Draw a four-way intersection or a roundabout. Set the lanes, markings and permitted turns.
    link: /docs/en/README.html#build-a-road
    image: roundabout-en
    alt: A roundabout and its four approaches in the road editor
  - title: Adjust signal timing
    text: Extend the north–south green light by five seconds. Watch the queues on the cross street.
    link: /docs/en/README.html#compare-traffic-plans
    image: signal-en
    alt: Permitted turns and the signal cycle at a four-way intersection
  - title: Drive in the rain
    text: Switch to the hood view, turn on the wipers and follow another car around a bend on wet pavement.
    link: /docs/en/README.html#drive-a-car
    image: rain-en
    alt: A view through the windshield on a rainy drive
question: The car ahead brakes hard. What if you react half a second later?
study: Compare in Conflict Lab
studyLink: /docs/en/README.html#compare-reaction-times
---

<script setup>
import Home from '@theme/Home.vue'
</script>

<Home />
