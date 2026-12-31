# Getting started

Open the [online demo](https://ziyuz.github.io/Movara/demo/) in a window at least 960 pixels wide. The tour starts automatically after a few seconds. Choose **Start now** to begin immediately or **Skip tour** to explore Harbor Avenue on your own. **Replay tour** in the top bar resets the demo traffic and starts the tour again.

When the tour ends, traffic keeps moving. Click **Take Over** on the driving bar to drive the car. Double-click a stopped vehicle to see whether it is waiting for a signal, a pedestrian or another vehicle.

Use the project menu at the top left to switch examples. Explore mixed traffic in **Conflict Lab** or follow a vehicle around the central roundabout in **Xinjiekou Square**.

The [Hasselt scene preview](./scenes/hasselt.md) follows a bus through Kolonel Dusartplein in Belgium. Explore seven routes and step inside the waiting room. Choose **Open in Movara** to watch the buses in the simulation, or pick a route to drive.

The demo starts in **Quality** mode. If motion stutters, select **Smooth** in the top bar. The tour continues and your browser remembers the choice.

To open a shared scene, choose **Open file or project** from the project menu and select the `.movara.zip` file (up to 256 MiB). The online demo reads it in your browser. You can import the full project, just the static scene, or just the traffic plans.

**Save your work before reloading or closing the tab.** A dot beside the project name marks edits made in this window. Finish editing the field and apply any pending draft, then press Ctrl+S (Cmd+S on Mac) or choose **Export project**. Check that the browser saved the `.movara.json` file. Use **Open file or project** to resume editing a saved project.

## Drive a car

Use the bicycle or footprint icon on the driving bar to follow a cyclist or pedestrian. Click **Take Over** and steer with A/D. On a bike, W pedals and S brakes. On foot, W walks forward, Shift + W runs and S steps back. **Hand Back** resumes automatic movement on the current path.

Select a car, switch to **Drive** and click **Take Over**. Use **Chase** to see the car and its surroundings or **Hood** to look ahead. In **Hood** view, the center mirror shows traffic behind you. The side mirrors cover the adjacent lanes. Use **Rear-view mirrors** on the driving bar to toggle all three.

To try driving in rain, switch to **Hood**, open **Weather** and choose **Rain**. The wipers start automatically in **Auto** mode. Press B to change their speed.

| Action | Keys |
| --- | --- |
| Accelerate and brake | W and S, or ↑ and ↓ |
| Steer left and right | A and D, or ← and → |
| Emergency brake | Space |
| Toggle reverse | R |
| Left indicator, right indicator, hazard lights | Q, E, H |
| Cycle wipers | B |

Tap to make a small adjustment. Hold to increase pressure and release to clear the input. After a collision, use **Clear Contact** to resume driving. To return control, align the car with its lane and click **Hand Back**.

## Build a road

Choose a blank project from the project menu. In **Road**, press R and click twice to draw a road. Draw a second road across the first to create an intersection. Press V to select the intersection and set its signal control.

Click to select an object and double-click to focus it. Enter a number and press Enter to apply it, or drag horizontally. Hold Shift for finer control or Ctrl/Cmd for larger changes. Press Esc while typing or dragging to cancel. Use Ctrl+K (Cmd+K on Mac) to find commands and loaded projects.

## Compare traffic plans

In **Traffic**, duplicate a plan. Change the green time for one approach while keeping the traffic volumes and random seed the same. Use **Run this plan** for each plan. Compare the number of stopped vehicles at the same simulation time in **Telemetry**.

## Compare reaction times

How much difference does half a second make when the car ahead brakes hard?

1. Open **Conflict Lab** from the project menu. In **Traffic**, select the first hard-braking plan, labeled **0.4 s**.
2. Open **Safety study** and choose **Sweep reaction delay** under **Plans**. Set **Start value** to 0.4, **End value** to 0.9 and **Levels** to 2. Use the same seed for both runs.
3. Click **Run trials**. Check that the braking event ran in both trials. Compare the time of first impact and the minimum predicted time to collision (**Min TTC**).

Choose **All plans** to compare the other scenarios. Export the results as CSV before starting a new study.

## Review a run

In **Simulate**, open **Replay** and drag the timeline or click an event marker. Live traffic continues while you review earlier frames. Click **Return to live** to catch up.

Use **Export recording** before resetting or switching sessions. The reset dialog shows the time range available in this window. Recording starts with the first frame received, which may be later than the start of the run. The project file stores roads and traffic plans.

## Choose a language

The home page, this guide and the Hasselt preview follow your browser’s language preferences. Use the globe in the top bar to select English or Simplified Chinese. The site remembers your choice. Select **Use browser language** to switch back to automatic selection. Pages available only in Chinese keep their original text.

## Run locally

For shared sessions or command-line control, follow the [Linux setup instructions](https://github.com/ZiyuZ/Movara#run-locally). The online demo runs each browser tab independently.
