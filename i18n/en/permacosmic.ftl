app-title = Permacosmic
app-comment = An application for permaculturists using COSMIC
app-keywords = COSMIC;Permaculture;Garden;Gardening;Agriculture;
about = About
repository = Repository
view = View
save = Save
cancel = Cancel

## Plants page

plants = Plants
plants-search = Search plants
plants-loading = Loading plants…
plants-load-error = Couldn't load the plant database: { $error }
plants-none-found = No plants match your search.
plants-none-selected = No plant selected.
plants-count = { $count ->
    [one] { $count } plant
   *[other] { $count } plants
}
plants-image-load-error = Couldn't load the plant's image: { $error }
plants-save-error = Couldn't save the plant: { $error }
plants-delete-error = Couldn't delete the plant: { $error }
plants-restore-error = Couldn't restore hidden plants: { $error }
plants-restore-hidden = Restore Hidden Plants
filter-any-layer = Any layer
filter-any-function = Any function

section-growing = Growing conditions
section-uses = Uses
section-notes = Notes

field-layer = Layer
field-lifecycle = Lifecycle
field-zones = Hardiness zones (USDA)
field-height = Height
field-spread = Spread
field-sun = Sun
field-water = Water
field-functions = Functions
field-edible-parts = Edible parts

value-unknown = Unknown
value-none = None
value-zones = { $min } to { $max }
value-zones-short = Zones { $min }–{ $max }
value-metres = { $metres } m

field-common-name = Common name
field-scientific-name = Scientific name
field-family = Family

## Editing plants

plant-add = Add Plant
plant-edit = Edit
plant-edit-title = Edit Plant
plant-delete = Delete
plant-delete-title = Delete { $name }?
plant-delete-body = This plant and its image will be permanently deleted. If it's recorded in your homestead or journal, it will be hidden instead so your records are kept.
plant-delete-builtin-body = This built-in plant will be hidden. You can bring it back with Plants › Restore Hidden Plants.

editor-image-choose = Choose Image…
editor-image-change = Change Image…
editor-image-remove = Remove Image
editor-image-filter = Images
editor-image-not-local = The chosen image isn't a local file.
editor-image-error = Couldn't use that image: { $error }
editor-zones-to = to
editor-height-metres = Height (m)
editor-spread-metres = Spread (m)
editor-error-name = Enter a common name.
editor-error-zones-both = Choose both a minimum and a maximum hardiness zone, or neither.
editor-error-zones-order = The minimum hardiness zone must not be higher than the maximum.
editor-error-height = Height must be a number of metres.
editor-error-spread = Spread must be a number of metres.

## Guilds

guilds = Guilds
guilds-loading = Loading guilds…
guilds-load-error = Couldn't load guilds: { $error }
guilds-save-error = Couldn't save the guild: { $error }
guilds-empty = No guilds yet. A guild is a group of plants that support each other, usually around a central tree or crop.
guild-new = New Guild
guild-new-name = New guild
guild-untitled = Untitled guild
guild-name = Guild name
guild-summary = { $count ->
    [one] { $count } plant
   *[other] { $count } plants
}
guild-summary-central = { $name } · { $count ->
    [one] { $count } plant
   *[other] { $count } plants
}
guild-delete = Delete Guild
guild-delete-title = Delete { $name }?
guild-delete-body = The guild will be permanently deleted. Its plants stay in the plant database.
guild-plants = Plants in this guild
guild-no-plants = No plants yet. Search below to add one; the first plant you add becomes the central plant.
guild-add-plant = Add a plant
guild-central = Central plant
guild-make-central = Make central plant
guild-remove-plant = Remove from guild
guild-quantity = Quantity
guild-member-details = { $layer } · { $zones }
guild-member-hidden = { $details } · hidden
guild-notes-placeholder = Spacing, planting order, observations…
guild-roles = Roles
guild-role-missing = Not filled yet. Suggestions:
guild-layers = Layers
guild-layer-filled = { $layer }: { $plants }
guild-layers-empty = Empty: { $layers }
guild-zones-unknown = No hardiness zones known for these plants.
guild-zones-shared = Every plant grows in zones { $min } to { $max }.
guild-zones-conflict = No single hardiness zone suits every plant in this guild.

## Homestead

homestead = Homestead
homestead-loading = Loading your homestead…
homestead-load-error = Couldn't load your homestead: { $error }
homestead-save-error = Couldn't save: { $error }
homestead-empty = No areas yet. Add your beds, orchard, food forest and other growing areas to record what's planted where.
homestead-site-zone = Your hardiness zone (USDA)
homestead-no-zone = No zone
area-new = New Area
area-new-name = New area
area-untitled = Untitled area
area-name = Area name
area-delete = Delete Area
area-delete-title = Delete { $name }?
area-delete-body = The area and all of its plantings will be permanently deleted.
area-kind = Kind
area-permaculture-zone = Permaculture zone
area-size = Size (m²)
area-sun = Sun
area-summary = { $kind } · { $count ->
    [one] { $count } planting
   *[other] { $count } plantings
}
area-error-size = Size must be a number of square metres.
area-plantings = Plantings
area-no-plantings = Nothing planted here yet. Search below to add a plant, or plant a whole guild.
area-add-plant = Add a plant
area-add-guild = Plant a guild…
area-show-past = Show finished and dead plantings
planting-summary = { $status } · ×{ $quantity }
planting-summary-dated = { $status } · ×{ $quantity } · { $date }
planting-outside-zone = Not hardy in your zone ({ $min }–{ $max })
planting-edit-title = Planting
planting-variety = Variety or cultivar
planting-quantity = Quantity
planting-status = Status
planting-area = Area
planting-planted-on = Date planted (YYYY-MM-DD)
planting-today = Today
planting-from-guild = Planted as part of { $guild }
planting-delete = Delete Planting
planting-error-date = Enter the date as YYYY-MM-DD, or leave it empty.

perm-zone-0 = Zone 0 · House
perm-zone-1 = Zone 1 · Daily visits
perm-zone-2 = Zone 2 · Frequent care
perm-zone-3 = Zone 3 · Main crops
perm-zone-4 = Zone 4 · Semi-wild
perm-zone-5 = Zone 5 · Wilderness

area-kind-bed = Garden bed
area-kind-orchard = Orchard
area-kind-food-forest = Food forest
area-kind-greenhouse = Greenhouse
area-kind-containers = Containers
area-kind-hedgerow = Hedgerow
area-kind-pasture = Pasture
area-kind-other = Other

planting-status-planned = Planned
planting-status-growing = Growing
planting-status-finished = Finished
planting-status-died = Died

## Journal

journal = Journal
journal-loading = Loading the journal…
journal-load-error = Couldn't load the journal: { $error }
journal-save-error = Couldn't save: { $error }
journal-new = New Entry
journal-search = Search the journal
journal-kind-all = All entries
journal-empty = Nothing here yet. Use New Entry to record what you see, do or harvest.
journal-no-matches = No entries match.
journal-harvests = Harvests in { $year }
journal-harvests-empty = No harvests recorded in { $year }.
journal-previous-year = Previous year
journal-next-year = Next year
journal-unlinked = Not linked to a plant
journal-harvest-count = { $count ->
    [one] { $count } harvest
   *[other] { $count } harvests
}
journal-photo-count = { $count ->
    [one] { $count } photo
   *[other] { $count } photos
}
journal-amount-unit = { $amount } { $unit }
journal-new-title = New Entry
journal-edit-title = Edit Entry
journal-date = Date (YYYY-MM-DD)
journal-kind = Kind
journal-amount = Amount harvested
journal-unit = Unit
journal-text = Notes
journal-photos = Photos
journal-add-photos = Add Photos…
journal-photos-choose = Choose Photos
journal-photo-remove = Remove photo
journal-photo-loading = Loading photo…
journal-delete = Delete Entry
planting-journal-total = Harvested so far: { $amounts }
planting-journal-empty = No journal entries for this planting yet.
planting-journal-more = { $count ->
    [one] { $count } older entry is in the Journal.
   *[other] { $count } older entries are in the Journal.
}
planting-journal-add = Add Journal Entry
journal-delete-title = Delete this entry?
journal-delete-body = The entry and its photos will be permanently deleted.
journal-error-date = Enter the date as YYYY-MM-DD.
journal-error-amount = Enter the amount as a number greater than zero, or leave it empty.
journal-error-empty = Write a note, add a photo or record an amount.

entry-kind-observation = Observation
entry-kind-harvest = Harvest
entry-kind-problem = Problem
entry-kind-weather = Weather
entry-kind-note = Note

unit-kg = kg
unit-g = g
unit-items = items
unit-bunches = bunches
unit-l = litres

## Site map

site-map = Site Map
site-map-loading = Loading the site map…
site-map-load-error = Couldn't load the site map: { $error }
site-map-save-error = Couldn't save the site map: { $error }
site-map-zoom-in = Zoom in
site-map-zoom-out = Zoom out
site-map-fit = Show everything
site-map-grid = Grid
site-map-snap = Snap to grid
site-map-start = Select an area below and draw its outline, or add a background picture such as an aerial photo to trace over.
site-map-areas = Areas
site-map-no-areas = Add areas on the Homestead page to draw them here.
site-map-on-map = On the map
site-map-not-on-map = Not on the map yet
site-map-drawing = Drawing { $area }
site-map-drawing-help = Click on the map to add corners; with Snap to grid on, they land on the nearest grid point. Click the first corner or press Enter to finish, Backspace removes the last corner and Escape cancels. Drag with the right mouse button to move the map.
site-map-corners = { $count ->
    [one] { $count } corner
   *[other] { $count } corners
}
site-map-finish = Finish
site-map-undo = Undo Corner
site-map-placing = Placing { $planting }
site-map-placing-help = Click on the map where it grows. Escape cancels.
site-map-measured = Outline: { $size } m²
site-map-recorded = Recorded size: { $size } m²
site-map-use-measured = Use Outline Size
site-map-corner-help = Drag the corners on the map to adjust the outline.
site-map-redraw = Redraw Outline
site-map-remove-outline = Remove Outline
site-map-no-outline = This area isn't on the map yet.
site-map-draw = Draw Outline
site-map-plantings = Plantings
site-map-place = Place
site-map-show = Show
site-map-move = Move
site-map-remove-planting = Remove from Map
site-map-spread = Drawn { $spread } m wide, its mature spread.
site-map-drag-help = Drag it on the map to move it.
site-map-background = Background picture
site-map-background-help = An aerial photo, survey or sketch of the site, to draw over.
site-map-background-add = Add Picture…
site-map-background-change = Change Picture…
site-map-background-remove = Remove Picture
site-map-background-choose = Choose a Background Picture
site-map-background-width = Width on the ground (m)
site-map-metres = { $length } m
site-map-north = N

## Calendar and tasks

calendar = Calendar
calendar-loading = Loading tasks…
calendar-load-error = Couldn't load tasks: { $error }
calendar-save-error = Couldn't save: { $error }
calendar-today = Today
calendar-previous-month = Previous month
calendar-next-month = Next month
calendar-month = { $month } { $year }
date-long = { $day } { $month } { $year }
calendar-show-all = Show All Tasks
calendar-day-empty = Nothing on this day.
calendar-planted = Planted { $plant } in { $area }
calendar-day-tasks = { $count ->
    [one] { $count } task
   *[other] { $count } tasks
}
task-new = New Task
agenda-overdue = Overdue
agenda-today = Today
agenda-this-week = Next 7 days
agenda-later = Later
agenda-undated = No date
agenda-done = Completed
agenda-empty = Nothing to do. Add a task with New Task.
agenda-show-done = Show completed tasks
planned-plantings = Planned plantings without a task
planned-planting-add-task = Add Task
task-plant-title = Plant { $plant } in { $area }
task-due = Due { $date }
task-done-on = Done { $date }
task-mark-done = Mark as done
task-new-title = New Task
task-edit-title = Edit Task
task-title = Title
task-category = Category
task-due-on = Due date (YYYY-MM-DD)
task-recurrence = Repeats
task-area = Area
task-planting = Planting
task-delete = Delete Task
task-error-title = Enter a title.
task-error-date = Enter the due date as YYYY-MM-DD, or leave it empty.
task-plant-note = Completing this task marks the planting as growing.

task-category-sow = Sow
task-category-plant = Plant
task-category-prune = Prune
task-category-harvest = Harvest
task-category-water = Water
task-category-feed = Feed
task-category-mulch = Mulch
task-category-maintain = Maintenance
task-category-other = Other

recurrence-never = Doesn't repeat
recurrence-weekly = Every week
recurrence-monthly = Every month
recurrence-yearly = Every year

month-1 = January
month-2 = February
month-3 = March
month-4 = April
month-5 = May
month-6 = June
month-7 = July
month-8 = August
month-9 = September
month-10 = October
month-11 = November
month-12 = December

weekday-1 = Mon
weekday-2 = Tue
weekday-3 = Wed
weekday-4 = Thu
weekday-5 = Fri
weekday-6 = Sat
weekday-7 = Sun

## Layers

layer-canopy = Canopy
layer-sub-canopy = Sub-canopy
layer-shrub = Shrub
layer-herbaceous = Herbaceous
layer-groundcover = Groundcover
layer-vine = Vine
layer-root = Root
layer-fungal = Fungal

## Lifecycles

lifecycle-annual = Annual
lifecycle-biennial = Biennial
lifecycle-perennial = Perennial

## Sun and water

sun-full = Full sun
sun-partial = Partial shade
sun-shade = Full shade
water-low = Low
water-medium = Medium
water-high = High

## Functions

function-food = Food
function-medicinal = Medicinal
function-nitrogen-fixer = Nitrogen fixer
function-dynamic-accumulator = Dynamic accumulator
function-pollinator = Pollinator support
function-insectary = Beneficial insects
function-wildlife = Wildlife
function-chop-and-drop = Chop and drop
function-ground-cover = Ground cover
function-windbreak = Windbreak
function-hedge = Hedge
function-erosion-control = Erosion control
function-wood = Wood

## Edible parts

part-fruit = Fruit
part-nut = Nuts
part-seed = Seeds
part-leaves = Leaves
part-flowers = Flowers
part-stems = Stems
part-shoots = Shoots
part-roots = Roots and tubers
part-sap = Sap
part-mushroom = Mushroom
